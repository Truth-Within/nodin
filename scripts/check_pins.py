"""Supply-chain pin check (ADR-023).

Fails when a dependency could change without a reviewed commit:
- every npm dependency in package.json must be an exact version (no ranges, tags, URLs or git refs);
- package-lock.json must be lockfile v3, record the same direct versions, and resolve every
  package from registry.npmjs.org with an integrity hash;
- Cargo.lock must exist, and every Cargo package must come from crates.io or the workspace
  (git and alternative-registry sources are refused here and again by cargo-deny);
- every GitHub Actions `uses:` must name a published action (owner/repo@ref), never a local
  path or a docker:// image fetched at run time.
"""
import json
import pathlib
import re
import sys
import tomllib

root = pathlib.Path(__file__).resolve().parents[1]
errors: list[str] = []
EXACT = re.compile(r"^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$")
REGISTRY = "https://registry.npmjs.org/"

package = json.loads((root / "package.json").read_text(encoding="utf-8"))
lock = json.loads((root / "package-lock.json").read_text(encoding="utf-8"))
if lock.get("lockfileVersion") != 3:
    errors.append(f"package-lock.json lockfileVersion {lock.get('lockfileVersion')} (expected 3)")
packages = lock.get("packages", {})
root_entry = packages.get("", {})

for section in ("dependencies", "devDependencies", "optionalDependencies", "peerDependencies"):
    for name, spec in package.get(section, {}).items():
        if not EXACT.match(spec):
            errors.append(f"package.json {section}.{name} = {spec!r} is not an exact version")
        if root_entry.get(section, {}).get(name) != spec:
            errors.append(f"package-lock.json root {section}.{name} does not match package.json")
        installed = packages.get(f"node_modules/{name}", {}).get("version")
        if installed != spec:
            errors.append(f"package-lock.json resolves {name} to {installed}, package.json pins {spec}")

for path, entry in packages.items():
    if not path or entry.get("link"):
        continue
    resolved = entry.get("resolved", "")
    if not resolved.startswith(REGISTRY):
        errors.append(f"package-lock.json {path} resolved from {resolved or 'nowhere'}")
    if not entry.get("integrity", "").startswith("sha512-"):
        errors.append(f"package-lock.json {path} has no sha512 integrity hash")

cargo_lock = root / "Cargo.lock"
if not cargo_lock.is_file():
    errors.append("Cargo.lock is missing")
else:
    for crate in tomllib.loads(cargo_lock.read_text(encoding="utf-8")).get("package", []):
        source = crate.get("source")
        if source is None:
            continue
        if source != "registry+https://github.com/rust-lang/crates.io-index":
            errors.append(f"Cargo.lock {crate['name']} {crate['version']} comes from {source}")
        elif not crate.get("checksum"):
            errors.append(f"Cargo.lock {crate['name']} {crate['version']} has no checksum")

uses = re.compile(r"^\s*-?\s*uses:\s*(\S+)", re.M)
for workflow in sorted((root / ".github" / "workflows").glob("*.y*ml")):
    for ref in uses.findall(workflow.read_text(encoding="utf-8")):
        if ref.startswith(("./", "docker://")) or not re.match(r"^[\w.-]+/[\w./-]+@[\w.-]+$", ref):
            errors.append(f"{workflow.name}: action reference {ref!r} is not owner/repo@ref")

if errors:
    print("Dependency pin check failed:", *errors, sep="\n  ")
    sys.exit(1)
print(f"Dependency pin check passed: {len(packages) - 1} npm packages, Cargo.lock sources, workflow actions.")
