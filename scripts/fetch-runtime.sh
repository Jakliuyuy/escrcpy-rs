#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
SUMS_FILE="${SCRIPT_DIR}/SHA256SUMS.runtime"
RUNTIME_DIR="${REPO_ROOT}/runtime"
CACHE_DIR="${RUNTIME_DIR}/.cache"
VERIFY_ONLY=0
REQUIRE_PRESENT=0

SCRCPY_ARCHIVE="scrcpy-win64-v5.0.1.zip"
SCRCPY_URL="https://github.com/Genymobile/scrcpy/releases/download/v5.0.1/scrcpy-win64-v5.0.1.zip"

GNIREHTET_ARCHIVE="gnirehtet-rust-win64-v2.5.1.zip"
GNIREHTET_URL="https://github.com/Genymobile/gnirehtet/releases/download/v2.5.1/gnirehtet-rust-win64-v2.5.1.zip"

usage() {
  cat <<'EOF'
Usage: fetch-runtime.sh [OPTIONS]

Downloads, SHA-256 verifies, and extracts official scrcpy & gnirehtet runtimes.

Options:
  --verify-only       Validate SHA256SUMS.runtime and verify any cached archives without downloading
  --require-present   With --verify-only, fail if archives or extracted runtimes are absent
  --runtime-dir DIR   Target runtime directory (default: <repo>/runtime)
  --cache-dir DIR     Archive cache directory (default: <runtime-dir>/.cache)
  -h, --help          Show this help
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --verify-only)
      VERIFY_ONLY=1
      shift
      ;;
    --require-present)
      REQUIRE_PRESENT=1
      shift
      ;;
    --runtime-dir)
      RUNTIME_DIR="$2"
      CACHE_DIR="${RUNTIME_DIR}/.cache"
      shift 2
      ;;
    --cache-dir)
      CACHE_DIR="$2"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

compute_sha256() {
  local file="$1"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$file" | awk '{print tolower($1)}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$file" | awk '{print tolower($1)}'
  else
    echo "Error: neither sha256sum nor shasum found" >&2
    exit 1
  fi
}

expected_hash_for() {
  local archive="$1"
  awk -v target="$archive" '$2 == target { print tolower($1) }' "${SUMS_FILE}"
}

validate_sums_file() {
  if [[ ! -f "${SUMS_FILE}" ]]; then
    echo "Error: missing checksum manifest ${SUMS_FILE}" >&2
    exit 1
  fi
  for archive in "${SCRCPY_ARCHIVE}" "${GNIREHTET_ARCHIVE}"; do
    local hash
    hash="$(expected_hash_for "${archive}")"
    if [[ ! "${hash}" =~ ^[0-9a-f]{64}$ ]]; then
      echo "Error: invalid or missing SHA-256 entry for ${archive} in ${SUMS_FILE}" >&2
      exit 1
    fi
  done
}

verify_archive() {
  local archive="$1"
  local file_path="${CACHE_DIR}/${archive}"
  local expected actual
  expected="$(expected_hash_for "${archive}")"
  if [[ ! -f "${file_path}" ]]; then
    return 1
  fi
  actual="$(compute_sha256 "${file_path}")"
  if [[ "${actual}" != "${expected}" ]]; then
    echo "SHA-256 MISMATCH for ${archive}: expected ${expected}, got ${actual}" >&2
    exit 1
  fi
  echo "[OK] ${archive} SHA-256 verified (${actual})"
  return 0
}

download_if_needed() {
  local archive="$1"
  local url="$2"
  local file_path="${CACHE_DIR}/${archive}"
  mkdir -p "${CACHE_DIR}"

  if verify_archive "${archive}"; then
    return 0
  fi

  echo "Downloading ${archive} from ${url} ..."
  curl -fsSL --retry 3 --retry-delay 2 -o "${file_path}.tmp" "${url}"
  mv "${file_path}.tmp" "${file_path}"
  verify_archive "${archive}"
}

extract_stripped() {
  local archive="$1"
  local expected_prefix="$2"
  local dest_dir="$3"
  local file_path="${CACHE_DIR}/${archive}"
  local tmp_extract
  tmp_extract="$(mktemp -d)"

  unzip -q -o "${file_path}" -d "${tmp_extract}"
  rm -rf "${dest_dir}"
  mkdir -p "${dest_dir}"

  if [[ -d "${tmp_extract}/${expected_prefix}" ]]; then
    cp -R "${tmp_extract}/${expected_prefix}/." "${dest_dir}/"
  else
    # Fallback if archive has a single top-level directory with slightly different name
    local first_dir
    first_dir="$(find "${tmp_extract}" -mindepth 1 -maxdepth 1 -type d | head -n 1)"
    if [[ -n "${first_dir}" ]]; then
      cp -R "${first_dir}/." "${dest_dir}/"
    else
      cp -R "${tmp_extract}/." "${dest_dir}/"
    fi
  fi

  rm -rf "${tmp_extract}"
  echo "[OK] Extracted ${archive} -> ${dest_dir}"
}

validate_sums_file
echo "[OK] Checksum manifest ${SUMS_FILE} validated"

if [[ "${VERIFY_ONLY}" -eq 1 ]]; then
  missing=0
  for archive in "${SCRCPY_ARCHIVE}" "${GNIREHTET_ARCHIVE}"; do
    if ! verify_archive "${archive}"; then
      echo "[INFO] Cached archive not present: ${CACHE_DIR}/${archive}"
      missing=1
    fi
  done

  for rel in "scrcpy/scrcpy-server" "gnirehtet/gnirehtet.apk"; do
    if [[ -f "${RUNTIME_DIR}/${rel}" ]]; then
      echo "[OK] Extracted runtime present: ${RUNTIME_DIR}/${rel}"
    else
      echo "[INFO] Extracted runtime not present: ${RUNTIME_DIR}/${rel}"
      missing=1
    fi
  done

  if [[ "${REQUIRE_PRESENT}" -eq 1 && "${missing}" -ne 0 ]]; then
    echo "Error: required runtime files are missing" >&2
    exit 1
  fi
  exit 0
fi

for cmd in curl unzip; do
  if ! command -v "${cmd}" >/dev/null 2>&1; then
    echo "Error: required command '${cmd}' not found" >&2
    exit 1
  fi
done

download_if_needed "${SCRCPY_ARCHIVE}" "${SCRCPY_URL}"
download_if_needed "${GNIREHTET_ARCHIVE}" "${GNIREHTET_URL}"

extract_stripped "${SCRCPY_ARCHIVE}" "scrcpy-win64-v5.0.1" "${RUNTIME_DIR}/scrcpy"
extract_stripped "${GNIREHTET_ARCHIVE}" "gnirehtet-rust-win64" "${RUNTIME_DIR}/gnirehtet"

echo "All runtimes verified and extracted under ${RUNTIME_DIR}"
