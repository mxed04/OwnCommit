import * as fs from 'node:fs';
import * as path from 'node:path';
import { POLICY_MODES, PolicyMode } from './types';

/**
 * Identity keys strictly forbidden in repository `.owncommit.toml` files (Safety Rule 10.2).
 * Mirrors `crates/owncommit-core/src/config.rs::has_forbidden_repo_identity_keys`.
 */
export const FORBIDDEN_IDENTITY_KEYS: readonly string[] = [
  'identity',
  'identities',
  'owner_identity',
  'default_identity',
  'path_mappings',
  'owner',
  'author',
  'user_name',
  'user_email',
  'name',
  'email',
] as const;

const FORBIDDEN_IDENTITY_KEY_SET = new Set<string>(FORBIDDEN_IDENTITY_KEYS);

export class SafetyRuleViolationError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'SafetyRuleViolationError';
  }
}

export function assertValidPolicy(policy: string): asserts policy is PolicyMode {
  if (!(POLICY_MODES as readonly string[]).includes(policy)) {
    throw new Error(
      `Invalid OwnCommit policy '${policy}'. Expected one of: ${POLICY_MODES.join(', ')}.`,
    );
  }
}

/**
 * Enforces Safety Rule 10.2 before writing `.owncommit.toml`:
 * rejects any object containing owner identity keys at top level or inside nested sections.
 */
export function assertNoIdentityKeys(config: Record<string, unknown>, scope = 'root'): void {
  for (const [key, value] of Object.entries(config)) {
    const normalized = key.trim().toLowerCase();
    if (FORBIDDEN_IDENTITY_KEY_SET.has(normalized)) {
      throw new SafetyRuleViolationError(
        `Safety Rule 10.2 violation: repository .owncommit.toml cannot contain identity key '${key}' (scope: ${scope}). Store identities in user config instead.`,
      );
    }
    if (value !== null && typeof value === 'object' && !Array.isArray(value)) {
      assertNoIdentityKeys(value as Record<string, unknown>, `${scope}.${key}`);
    }
  }
}

type MultilineQuote = '"""' | "'''" | null;

interface TomlScanState {
  multilineQuote: MultilineQuote;
  bracketDepth: number;
}

function advanceTomlLineState(line: string, prev: TomlScanState): TomlScanState {
  let multilineQuote = prev.multilineQuote;
  let bracketDepth = prev.bracketDepth;
  let i = 0;

  while (i < line.length) {
    if (multilineQuote === '"""') {
      if (line[i] === '\\') {
        i += 2;
        continue;
      }
      if (line.startsWith('"""', i)) {
        multilineQuote = null;
        i += 3;
        continue;
      }
      i += 1;
      continue;
    }

    if (multilineQuote === "'''") {
      if (line.startsWith("'''", i)) {
        multilineQuote = null;
        i += 3;
        continue;
      }
      i += 1;
      continue;
    }

    const ch = line[i];
    if (ch === '#') {
      break;
    }
    if (line.startsWith('"""', i)) {
      multilineQuote = '"""';
      i += 3;
      continue;
    }
    if (line.startsWith("'''", i)) {
      multilineQuote = "'''";
      i += 3;
      continue;
    }
    if (ch === '"') {
      i += 1;
      while (i < line.length) {
        if (line[i] === '\\') {
          i += 2;
          continue;
        }
        if (line[i] === '"') {
          i += 1;
          break;
        }
        i += 1;
      }
      continue;
    }
    if (ch === "'") {
      i += 1;
      while (i < line.length && line[i] !== "'") {
        i += 1;
      }
      if (i < line.length) {
        i += 1;
      }
      continue;
    }
    if (ch === '[') {
      bracketDepth += 1;
    } else if (ch === ']' && bracketDepth > 0) {
      bracketDepth -= 1;
    }
    i += 1;
  }

  return { multilineQuote, bracketDepth };
}

function isTomlSectionHeader(line: string, stateAtStart: TomlScanState): boolean {
  if (stateAtStart.multilineQuote !== null || stateAtStart.bracketDepth > 0) {
    return false;
  }
  const trimmed = line.trim();
  return trimmed.startsWith('[');
}

function extractInlineCommentSuffix(rawAfterEquals: string): string {
  let inDouble = false;
  let inSingle = false;
  for (let i = 0; i < rawAfterEquals.length; i += 1) {
    const ch = rawAfterEquals[i];
    if (inDouble) {
      if (ch === '\\') {
        i += 1;
        continue;
      }
      if (ch === '"') {
        inDouble = false;
      }
      continue;
    }
    if (inSingle) {
      if (ch === "'") {
        inSingle = false;
      }
      continue;
    }
    if (ch === '"') {
      inDouble = true;
    } else if (ch === "'") {
      inSingle = true;
    } else if (ch === '#') {
      return ` ${rawAfterEquals.slice(i).trimEnd()}`;
    }
  }
  return '';
}

function stripTomlQuotes(rawValue: string): string | null {
  const trimmed = rawValue.trim();
  if (
    (trimmed.startsWith('"') && trimmed.endsWith('"') && trimmed.length >= 2) ||
    (trimmed.startsWith("'") && trimmed.endsWith("'") && trimmed.length >= 2)
  ) {
    return trimmed.slice(1, -1);
  }
  return null;
}

/**
 * Scans `.owncommit.toml` text for any forbidden identity keys at root or inside `[ci]`.
 */
export function findForbiddenIdentityKeysInToml(content: string): string[] {
  const found: string[] = [];
  let state: TomlScanState = { multilineQuote: null, bracketDepth: 0 };
  let currentSection = '';
  const lines = content.split(/\r?\n/);

  for (const line of lines) {
    if (isTomlSectionHeader(line, state)) {
      const headerMatch = line.trim().match(/^\[+([^\]]+)\]+/);
      currentSection = headerMatch ? headerMatch[1].trim().toLowerCase() : '';
      state = advanceTomlLineState(line, state);
      continue;
    }

    if (state.multilineQuote === null && state.bracketDepth === 0) {
      const keyMatch = line.match(/^\s*([A-Za-z0-9_-]+)\s*=/);
      if (keyMatch && (currentSection === '' || currentSection === 'ci')) {
        const key = keyMatch[1].toLowerCase();
        if (FORBIDDEN_IDENTITY_KEY_SET.has(key) && !found.includes(keyMatch[1])) {
          found.push(keyMatch[1]);
        }
      }
    }

    state = advanceTomlLineState(line, state);
  }

  return found;
}

/**
 * Reads the root `policy` key from `<repoRoot>/.owncommit.toml`, or `null` if absent.
 */
export function readRepoPolicyFromContent(content: string): PolicyMode | null {
  let state: TomlScanState = { multilineQuote: null, bracketDepth: 0 };
  const lines = content.split(/\r?\n/);

  for (const line of lines) {
    if (isTomlSectionHeader(line, state)) {
      break;
    }
    if (state.multilineQuote === null && state.bracketDepth === 0) {
      const match = line.match(/^\s*policy\s*=\s*(.+)$/);
      if (match) {
        const commentLess = match[1].replace(/\s+#.*$/, '').trim();
        const unquoted = stripTomlQuotes(commentLess);
        if (unquoted && (POLICY_MODES as readonly string[]).includes(unquoted)) {
          return unquoted as PolicyMode;
        }
      }
    }
    state = advanceTomlLineState(line, state);
  }

  return null;
}

/**
 * Safely updates or inserts top-level `policy = "<mode>"` inside `.owncommit.toml` content
 * while preserving `[ci]`, `allowlist`, `[[rules]]`, comments, and formatting.
 */
export function updateRepoPolicyContent(
  existingContent: string | null,
  policy: PolicyMode,
): string {
  assertValidPolicy(policy);

  if (existingContent === null || existingContent.trim().length === 0) {
    return `policy = "${policy}"\n`;
  }

  const eol = existingContent.includes('\r\n') ? '\r\n' : '\n';
  const lines = existingContent.split(/\r?\n/);
  if (lines.length > 0 && lines[lines.length - 1] === '') {
    lines.pop();
  }

  let state: TomlScanState = { multilineQuote: null, bracketDepth: 0 };
  let firstSectionIndex = -1;
  let policyLineIndex = -1;

  for (let idx = 0; idx < lines.length; idx += 1) {
    const line = lines[idx];
    if (isTomlSectionHeader(line, state)) {
      firstSectionIndex = idx;
      break;
    }
    if (state.multilineQuote === null && state.bracketDepth === 0) {
      const match = line.match(/^(\s*)policy(\s*=\s*)(.+)$/);
      if (match && policyLineIndex === -1) {
        policyLineIndex = idx;
      }
    }
    state = advanceTomlLineState(line, state);
  }

  if (policyLineIndex !== -1) {
    const line = lines[policyLineIndex];
    const match = line.match(/^(\s*)policy(\s*=\s*)(.+)$/);
    const indent = match ? match[1] : '';
    const eq = match ? match[2] : ' = ';
    const comment = match ? extractInlineCommentSuffix(match[3]) : '';
    lines[policyLineIndex] = `${indent}policy${eq}"${policy}"${comment}`;
  } else if (firstSectionIndex !== -1) {
    // Insert top-level `policy` strictly BEFORE the first `[section]` / `[[section]]` header
    // so TOML keeps `policy` in the root table instead of nesting it under `[ci]` or `[[rules]]`.
    let insertIdx = firstSectionIndex;
    while (insertIdx > 0 && lines[insertIdx - 1].trim() === '') {
      insertIdx -= 1;
    }
    if (insertIdx === 0) {
      lines.splice(0, 0, `policy = "${policy}"`, '');
    } else {
      lines.splice(insertIdx, 0, `policy = "${policy}"`);
    }
  } else {
    lines.push(`policy = "${policy}"`);
  }

  return `${lines.join(eol)}${eol}`;
}

export function repoConfigPath(repoRoot: string): string {
  return path.join(repoRoot, '.owncommit.toml');
}

export function readRepoPolicy(repoRoot: string): PolicyMode | null {
  const filePath = repoConfigPath(repoRoot);
  if (!fs.existsSync(filePath)) {
    return null;
  }
  const content = fs.readFileSync(filePath, 'utf8');
  return readRepoPolicyFromContent(content);
}

/**
 * Safely updates `policy` in `<repoRoot>/.owncommit.toml` (creating the file if needed)
 * while preserving `[ci]`, `allowlist`, and `[[rules]]` and enforcing Safety Rule 10.2.
 */
export function updateRepoPolicyFile(repoRoot: string, policy: PolicyMode): string {
  assertValidPolicy(policy);
  const filePath = repoConfigPath(repoRoot);
  const existing = fs.existsSync(filePath) ? fs.readFileSync(filePath, 'utf8') : null;
  const updated = updateRepoPolicyContent(existing, policy);
  fs.writeFileSync(filePath, updated, 'utf8');
  return filePath;
}

/**
 * Generic checked repo config updater that enforces Safety Rule 10.2 by rejecting any
 * object carrying identity keys before mutating `<repoRoot>/.owncommit.toml`.
 */
export function updateRepoConfigFile(
  repoRoot: string,
  configPatch: { policy: PolicyMode } & Record<string, unknown>,
): string {
  assertNoIdentityKeys(configPatch);
  return updateRepoPolicyFile(repoRoot, configPatch.policy);
}
