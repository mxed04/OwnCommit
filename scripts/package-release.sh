#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: scripts/package-release.sh [OPTIONS]

Build and package a reproducible OwnCommit release archive and SHA256SUMS.txt.

Options:
  --target <triple>   Rust target triple (defaults to host target from rustc -vV)
  --out-dir <dir>     Output directory for archives and checksums (default: ./dist)
  -h, --help          Show this help message
EOF
}

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${REPO_ROOT}"

TARGET_OVERRIDE=""
OUT_DIR="${REPO_ROOT}/dist"

while [ "$#" -gt 0 ]; do
  case "$1" in
    --target)
      if [ "$#" -lt 2 ]; then
        echo "error: --target requires a value" >&2
        exit 2
      fi
      TARGET_OVERRIDE="$2"
      shift 2
      ;;
    --target=*)
      TARGET_OVERRIDE="${1#--target=}"
      shift
      ;;
    --out-dir)
      if [ "$#" -lt 2 ]; then
        echo "error: --out-dir requires a value" >&2
        exit 2
      fi
      OUT_DIR="$2"
      shift 2
      ;;
    --out-dir=*)
      OUT_DIR="${1#--out-dir=}"
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "error: unknown option '$1'" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if ! command -v cargo >/dev/null 2>&1; then
  if [ -x "${HOME:-}/.cargo/bin/cargo" ]; then
    export PATH="${HOME}/.cargo/bin:${PATH}"
  else
    echo "error: cargo not found in PATH" >&2
    exit 1
  fi
fi

if ! command -v rustc >/dev/null 2>&1; then
  echo "error: rustc not found in PATH" >&2
  exit 1
fi

VERSION="$(awk '
  /^\[workspace\.package\]/ { in_ws = 1; next }
  /^\[/ { in_ws = 0 }
  in_ws && /^[[:space:]]*version[[:space:]]*=/ {
    gsub(/.*=[[:space:]]*"/, "");
    gsub(/".*/, "");
    print;
    exit
  }
' "${REPO_ROOT}/Cargo.toml")"

if [ -z "${VERSION}" ]; then
  echo "error: failed to read [workspace.package].version from Cargo.toml" >&2
  exit 1
fi

HOST_TARGET="$(rustc -vV | awk '/^host:[[:space:]]+/ { print $2; exit }')"
if [ -n "${TARGET_OVERRIDE}" ]; then
  TARGET="${TARGET_OVERRIDE}"
else
  TARGET="${HOST_TARGET}"
fi

if [ -z "${TARGET}" ]; then
  echo "error: unable to determine target triple" >&2
  exit 1
fi

case "${TARGET}" in
  *windows*)
    BIN_NAME="owncommit.exe"
    ;;
  *)
    BIN_NAME="owncommit"
    ;;
esac

echo "Building owncommit v${VERSION} for ${TARGET}..."
if [ -n "${TARGET_OVERRIDE}" ]; then
  cargo build --release -p owncommit-cli --target "${TARGET}"
  BIN_PATH="${REPO_ROOT}/target/${TARGET}/release/${BIN_NAME}"
else
  cargo build --release -p owncommit-cli
  BIN_PATH="${REPO_ROOT}/target/release/${BIN_NAME}"
fi

if [ ! -f "${BIN_PATH}" ]; then
  echo "error: expected built binary not found at ${BIN_PATH}" >&2
  exit 1
fi

mkdir -p "${OUT_DIR}"
PKG_NAME="owncommit-v${VERSION}-${TARGET}"
ARCHIVE_NAME="${PKG_NAME}.tar.gz"
ARCHIVE_PATH="${OUT_DIR}/${ARCHIVE_NAME}"

STAGE_PARENT="$(mktemp -d "${TMPDIR:-/tmp}/owncommit-pkg.XXXXXX")"
trap 'rm -rf "${STAGE_PARENT}"' EXIT

STAGE_DIR="${STAGE_PARENT}/${PKG_NAME}"
mkdir -p "${STAGE_DIR}"

cp "${BIN_PATH}" "${STAGE_DIR}/${BIN_NAME}"
chmod 0755 "${STAGE_DIR}/${BIN_NAME}"

if [ -f "${REPO_ROOT}/README.md" ]; then
  cp "${REPO_ROOT}/README.md" "${STAGE_DIR}/README.md"
else
  echo "warning: README.md not found; skipping from bundle" >&2
fi

if [ -f "${REPO_ROOT}/LICENSE" ]; then
  cp "${REPO_ROOT}/LICENSE" "${STAGE_DIR}/LICENSE"
else
  echo "warning: LICENSE not found; skipping from bundle" >&2
fi

if [ -d "${REPO_ROOT}/adapters" ]; then
  cp -R "${REPO_ROOT}/adapters" "${STAGE_DIR}/adapters"
else
  echo "warning: adapters/ directory not found; skipping from bundle" >&2
fi

rm -f "${ARCHIVE_PATH}"

if tar --version 2>/dev/null | grep -q 'GNU tar'; then
  if [ -n "${SOURCE_DATE_EPOCH:-}" ]; then
    GZIP=-n tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@${SOURCE_DATE_EPOCH}" -czf "${ARCHIVE_PATH}" -C "${STAGE_PARENT}" "${PKG_NAME}"
  elif REPRO_EPOCH="$(stat -c %Y "${REPO_ROOT}/Cargo.toml" 2>/dev/null)"; then
    GZIP=-n tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@${REPRO_EPOCH}" -czf "${ARCHIVE_PATH}" -C "${STAGE_PARENT}" "${PKG_NAME}"
  else
    GZIP=-n tar --sort=name --owner=0 --group=0 --numeric-owner -czf "${ARCHIVE_PATH}" -C "${STAGE_PARENT}" "${PKG_NAME}"
  fi
else
  tar -czf "${ARCHIVE_PATH}" -C "${STAGE_PARENT}" "${PKG_NAME}"
fi

echo "Generating SHA256SUMS.txt in ${OUT_DIR}..."
(
  cd "${OUT_DIR}"
  archives=()
  for f in owncommit-*.tar.gz owncommit-*.zip; do
    if [ -f "${f}" ]; then
      archives+=("${f}")
    fi
  done

  if [ "${#archives[@]}" -eq 0 ]; then
    echo "error: no release archives found in ${OUT_DIR}" >&2
    exit 1
  fi

  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "${archives[@]}" > SHA256SUMS.txt
    sha256sum -c SHA256SUMS.txt
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "${archives[@]}" > SHA256SUMS.txt
    shasum -a 256 -c SHA256SUMS.txt
  else
    echo "error: neither sha256sum nor shasum is installed" >&2
    exit 1
  fi
)

echo "Packaged release bundle: ${ARCHIVE_PATH}"
echo "Checksums file: ${OUT_DIR}/SHA256SUMS.txt"
