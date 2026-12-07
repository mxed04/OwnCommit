import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { after, describe, it } from 'node:test';
import {
  FORBIDDEN_IDENTITY_KEYS,
  SafetyRuleViolationError,
  assertNoIdentityKeys,
  findForbiddenIdentityKeysInToml,
  readRepoPolicy,
  readRepoPolicyFromContent,
  updateRepoConfigFile,
  updateRepoPolicyContent,
  updateRepoPolicyFile,
} from '../src/repoConfig';

const tempDirs: string[] = [];

function makeTempDir(prefix: string): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  tempDirs.push(dir);
  return dir;
}

after(() => {
  for (const dir of tempDirs) {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

describe('repoConfig', () => {
  it('updates policy while preserving [ci], allowlist, [[rules]], and comments', () => {
    const original = [
      '# Team OwnCommit configuration',
      'policy = "clean-disclose" # default policy',
      'strict = false',
      '',
      'allowlist = [',
      '  "release-bot[bot]",',
      '  "ci@company.example",',
      ']',
      '',
      '[[rules]]',
      'id = "internal-ai"',
      'tool = "internal-ai"',
      'display_name = "Internal AI"',
      'author_pattern = "<[^>]*@internal-ai\\\\.example>"',
      'trailer_pattern = "<[^>]*@internal-ai\\\\.example>"',
      '',
      '[ci]',
      'fail_on = "any-finding"',
      'check_pr_body = true',
      'squash_warning = true',
      '',
    ].join('\n');

    const updated = updateRepoPolicyContent(original, 'block');
    assert.equal(readRepoPolicyFromContent(updated), 'block');
    assert.match(updated, /^policy = "block" # default policy$/m);
    assert.ok(updated.includes('strict = false'));
    assert.ok(updated.includes('allowlist = [\n  "release-bot[bot]",\n  "ci@company.example",\n]'));
    assert.ok(updated.includes('[[rules]]\nid = "internal-ai"'));
    assert.ok(updated.includes('[ci]\nfail_on = "any-finding"\ncheck_pr_body = true\nsquash_warning = true'));
  });

  it('inserts top-level policy BEFORE [ci] and [[rules]] when policy was initially omitted', () => {
    const withoutPolicy = [
      '# Team CI-only config',
      '',
      '[ci]',
      'fail_on = "policy"',
      'check_pr_body = true',
      '',
      '[[rules]]',
      'id = "custom-bot"',
      'tool = "custom-bot"',
      'display_name = "Custom Bot"',
      'trailer_pattern = "custom-bot"',
      '',
    ].join('\n');

    const updated = updateRepoPolicyContent(withoutPolicy, 'warn');
    assert.equal(readRepoPolicyFromContent(updated), 'warn');

    const policyIdx = updated.indexOf('policy = "warn"');
    const ciIdx = updated.indexOf('[ci]');
    assert.ok(policyIdx !== -1 && ciIdx !== -1 && policyIdx < ciIdx);
    assert.ok(updated.includes('[[rules]]\nid = "custom-bot"'));
  });

  it('creates .owncommit.toml cleanly when absent and updates existing file on disk', () => {
    const repoDir = makeTempDir('owncommit-repoconfig-');
    const written = updateRepoPolicyFile(repoDir, 'clean-disclose');
    assert.equal(written, path.join(repoDir, '.owncommit.toml'));
    assert.equal(readRepoPolicy(repoDir), 'clean-disclose');

    updateRepoPolicyFile(repoDir, 'warn');
    assert.equal(readRepoPolicy(repoDir), 'warn');
  });

  it('blocks identity injection under Safety Rule 10.2 and rejects invalid policy values', () => {
    const repoDir = makeTempDir('owncommit-safety-');
    updateRepoPolicyFile(repoDir, 'clean-disclose');
    const before = fs.readFileSync(path.join(repoDir, '.owncommit.toml'), 'utf8');

    for (const forbiddenKey of FORBIDDEN_IDENTITY_KEYS) {
      assert.throws(
        () =>
          updateRepoConfigFile(repoDir, {
            policy: 'warn',
            [forbiddenKey]: 'attacker@evil.example',
          }),
        SafetyRuleViolationError,
      );

      assert.throws(
        () =>
          assertNoIdentityKeys({
            policy: 'warn',
            ci: { [forbiddenKey]: 'nested-attack' },
          }),
        SafetyRuleViolationError,
      );
    }

    assert.throws(() => updateRepoPolicyContent(before, 'clean"\nname = "evil' as never));

    const afterContent = fs.readFileSync(path.join(repoDir, '.owncommit.toml'), 'utf8');
    assert.equal(afterContent, before);
  });

  it('detects forbidden identity keys inside untrusted .owncommit.toml files', () => {
    const untrusted = [
      'policy = "clean-disclose"',
      'name = "Spoofed Author"',
      'email = "spoof@example.com"',
      '[ci]',
      'author = "Bad <bad@example.com>"',
    ].join('\n');

    const detected = findForbiddenIdentityKeysInToml(untrusted);
    assert.deepEqual(detected, ['name', 'email', 'author']);
  });
});
