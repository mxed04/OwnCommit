#!/usr/bin/env sh
set -eu

usage() {
  cat <<'EOF'
Usage: scripts/install.sh [OPTIONS]

Install the OwnCommit CLI binary locally from source or from a release archive.

Options:
  --from-archive <tar.gz>    Install from a packaged .tar.gz release archive
  --checksums <SHA256SUMS>   Verify the archive against SHA256SUMS.txt before installing
  --prefix <dir>             Install prefix (binary placed in <dir>/bin; default: ~/.local)
  -h, --help                 Show this help message

Examples:
  ./scripts/install.sh
  ./scripts/install.sh --prefix /usr/local
  ./scripts/install.sh --from-archive dist/owncommit-v1.0.0-x86_64-unknown-linux-gnu.tar.gz \
    --checksums dist/SHA256SUMS.txt --prefix ~/.local
EOF
}

ARCHIVE_PATH=""
CHECKSUMS_PATH=""
PREFIX="${PREFIX:-${HOME:-}/.local}"

while [ "$#" -gt 0 ]; do
  case "$1" in
    --from-archive)
      if [ "$#" -lt 2 ]; then
        echo "error: --from-archive requires a file path" >&2
        exit 2
      fi
      ARCHIVE_PATH="$2"
      shift 2
      ;;
    --from-archive=*)
      ARCHIVE_PATH="${1#--from-archive=}"
      shift
      ;;
    --checksums)
      if [ "$#" -lt 2 ]; then
        echo "error: --checksums requires a file path" >&2
        exit 2
      fi
      CHECKSUMS_PATH="$2"
      shift 2
      ;;
    --checksums=*)
      CHECKSUMS_PATH="${1#--checksums=}"
      shift
      ;;
    --prefix)
      if [ "$#" -lt 2 ]; then
        echo "error: --prefix requires a directory path" >&2
        exit 2
      fi
      PREFIX="$2"
      shift 2
      ;;
    --prefix=*)
      PREFIX="${1#--prefix=}"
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

if [ -z "${PREFIX}" ] || [ "${PREFIX}" = "/.local" ]; then
  echo "error: cannot resolve install prefix (set HOME or pass --prefix <dir>)" >&2
  exit 1
fi

if [ -n "${CHECKSUMS_PATH}" ] && [ -z "${ARCHIVE_PATH}" ]; then
  echo "error: --checksums requires --from-archive" >&2
  exit 2
fi

BIN_DIR="${PREFIX%/}/bin"
DEST_BIN="${BIN_DIR}/owncommit"
TMP_WORK=""

cleanup() {
  if [ -n "${TMP_WORK}" ] && [ -d "${TMP_WORK}" ]; then
    rm -rf "${TMP_WORK}"
  fi
}
trap cleanup EXIT INT TERM

if [ -n "${ARCHIVE_PATH}" ]; then
  if [ ! -f "${ARCHIVE_PATH}" ]; then
    echo "error: archive not found: ${ARCHIVE_PATH}" >&2
    exit 1
  fi

  ARCHIVE_DIR="$(CDPATH= cd -- "$(dirname -- "${ARCHIVE_PATH}")" && pwd)"
  ARCHIVE_BASE="$(basename -- "${ARCHIVE_PATH}")"
  ARCHIVE_ABS="${ARCHIVE_DIR}/${ARCHIVE_BASE}"

  if [ -n "${CHECKSUMS_PATH}" ]; then
    if [ ! -f "${CHECKSUMS_PATH}" ]; then
      echo "error: checksums file not found: ${CHECKSUMS_PATH}" >&2
      exit 1
    fi

    TMP_WORK="$(CDPATH= cd -- "$(mktemp -d "${TMPDIR:-/tmp}/owncommit-install.XXXXXX")" && pwd)"
    FILTERED_SUM="${TMP_WORK}/expected.sha256"

    awk -v target="${ARCHIVE_BASE}" '
      {
        sub(/\r$/, "")
      }
      /^[[:space:]]*$/ { next }
      {
        file = $2
        sub(/^(\*|\.\/)/, "", file)
        if (file == target) {
          print $1 "  " target
          found = 1
        }
      }
      END {
        if (!found) exit 1
      }
    ' "${CHECKSUMS_PATH}" > "${FILTERED_SUM}" || {
      echo "error: no checksum entry found for '${ARCHIVE_BASE}' in ${CHECKSUMS_PATH}" >&2
      exit 1
    }

    echo "Verifying SHA-256 checksum for ${ARCHIVE_BASE}..."
    if command -v sha256sum >/dev/null 2>&1; then
      (cd "${ARCHIVE_DIR}" && sha256sum -c "${FILTERED_SUM}")
    elif command -v shasum >/dev/null 2>&1; then
      (cd "${ARCHIVE_DIR}" && shasum -a 256 -c "${FILTERED_SUM}")
    else
      echo "error: neither sha256sum nor shasum is installed to verify checksums" >&2
      exit 1
    fi
  else
    TMP_WORK="$(CDPATH= cd -- "$(mktemp -d "${TMPDIR:-/tmp}/owncommit-install.XXXXXX")" && pwd)"
  fi

  EXTRACT_DIR="${TMP_WORK}/extract"
  mkdir -p "${EXTRACT_DIR}"
  tar -xzf "${ARCHIVE_ABS}" -C "${EXTRACT_DIR}"

  SRC_BIN="$(find "${EXTRACT_DIR}" -maxdepth 3 -type f \( -name "owncommit" -o -name "owncommit.exe" \) | head -n 1)"
  if [ -z "${SRC_BIN}" ] || [ ! -f "${SRC_BIN}" ]; then
    echo "error: could not locate owncommit binary inside ${ARCHIVE_BASE}" >&2
    exit 1
  fi

  case "${SRC_BIN}" in
    *.exe)
      DEST_BIN="${BIN_DIR}/owncommit.exe"
      ;;
  esac
else
  SCRIPT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
  REPO_ROOT="$(CDPATH= cd -- "${SCRIPT_DIR}/.." && pwd)"

  if [ ! -f "${REPO_ROOT}/Cargo.toml" ]; then
    echo "error: Cargo.toml not found at ${REPO_ROOT}; pass --from-archive <tar.gz> instead" >&2
    exit 1
  fi

  if command -v cargo >/dev/null 2>&1; then
    CARGO_CMD="cargo"
  elif [ -n "${HOME:-}" ] && [ -x "${HOME}/.cargo/bin/cargo" ]; then
    CARGO_CMD="${HOME}/.cargo/bin/cargo"
    PATH="${HOME}/.cargo/bin:${PATH}"
    export PATH
  else
    echo "error: cargo not found in PATH; install Rust or use --from-archive <tar.gz>" >&2
    exit 1
  fi

  echo "Building owncommit release binary from ${REPO_ROOT}..."
  "${CARGO_CMD}" build --release --manifest-path "${REPO_ROOT}/Cargo.toml" -p owncommit-cli

  if [ -f "${REPO_ROOT}/target/release/owncommit" ]; then
    SRC_BIN="${REPO_ROOT}/target/release/owncommit"
  elif [ -f "${REPO_ROOT}/target/release/owncommit.exe" ]; then
    SRC_BIN="${REPO_ROOT}/target/release/owncommit.exe"
    DEST_BIN="${BIN_DIR}/owncommit.exe"
  else
    echo "error: built owncommit binary not found in ${REPO_ROOT}/target/release" >&2
    exit 1
  fi
fi

mkdir -p "${BIN_DIR}"
TMP_DEST="${BIN_DIR}/.owncommit.tmp.$$"
cp "${SRC_BIN}" "${TMP_DEST}"
chmod 0755 "${TMP_DEST}"
mv -f "${TMP_DEST}" "${DEST_BIN}"

echo "Installed owncommit to ${DEST_BIN}"
if "${DEST_BIN}" --version >/dev/null 2>&1; then
  echo "Verified: $("${DEST_BIN}" --version)"
fi

case ":${PATH:-}:" in
  *":${BIN_DIR}:"*)
    ;;
  *)
    printf '\nNote: %s is not currently in your PATH.\n' "${BIN_DIR}"
    printf 'Add it to your shell profile (~/.bashrc, ~/.zshrc, or ~/.profile):\n'
    printf '  export PATH="%s:$PATH"\n' "${BIN_DIR}"
    ;;
esac
