#!/usr/bin/env bash
# Hotfix: PR #27 left ",," in embedded dashboard i18n → SPA SyntaxError.
# Same-length binary patch — no cargo rebuild. Restart bluestation-bs after.
set -euo pipefail

BIN="${1:-}"
if [[ -z "$BIN" ]]; then
  for c in \
    ./target/release/bluestation-bs \
    /root/flowstation/target/release/bluestation-bs \
    /opt/flowstation/bluestation-bs \
    /opt/tetra-bluestation/bluestation-bs \
    "$(command -v bluestation-bs 2>/dev/null || true)"; do
    [[ -n "$c" && -f "$c" ]] && BIN="$c" && break
  done
fi

if [[ -z "${BIN}" || ! -f "$BIN" ]]; then
  echo "Usage: $0 /path/to/bluestation-bs" >&2
  echo "Could not find binary automatically." >&2
  exit 1
fi

python3 - "$BIN" <<'PY'
import sys, shutil, os
path = sys.argv[1]
with open(path, "rb") as f:
    data = f.read()

# Same-length: ",," → ", " (JS allows whitespace after commas)
patches = [
    (b"aioc_advanced:'Advanced (optional)',,aioc_enable",
     b"aioc_advanced:'Advanced (optional)', aioc_enable"),
    (b"aioc_advanced:'Avanzado (opcional)',,aioc_enable",
     b"aioc_advanced:'Avanzado (opcional)', aioc_enable"),
]
# Also catch if other locales somehow got the typo with same English key fragment
generic = (b"aioc_advanced:",)  # only replace known full patterns above

changed = 0
out = data
for old, new in patches:
    assert len(old) == len(new), (len(old), len(new))
    n = out.count(old)
    if n:
        out = out.replace(old, new)
        changed += n
        print(f"patched {n}x: {old.decode('utf-8', 'replace')[:40]}...")

if changed == 0:
    # Already fixed, or different build
    if b"aioc_advanced:'Advanced (optional)', aioc_enable" in out or b"aioc_advanced:'Advanced (optional)',aioc_enable" in out:
        if b",,aioc_enable" not in out and b"optional)',,aioc" not in out and b"opcional)',,aioc" not in out:
            print(f"OK: {path} already looks patched (no double-comma after aioc_advanced).")
            sys.exit(0)
    print("ERROR: broken pattern not found in binary.", file=sys.stderr)
    print("Is this the AIOC-preset build? Try strings | grep aioc_advanced", file=sys.stderr)
    sys.exit(2)

bak = path + ".pre-js-comma-hotfix"
if not os.path.exists(bak):
    shutil.copy2(path, bak)
    print(f"backup: {bak}")
else:
    print(f"backup exists: {bak}")

tmp = path + ".tmp-hotfix"
with open(tmp, "wb") as f:
    f.write(out)
os.chmod(tmp, os.stat(path).st_mode)
os.replace(tmp, path)
print(f"wrote {path} ({changed} replacement(s))")
print("Restart bluestation-bs now (one instance only).")
PY
