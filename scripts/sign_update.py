"""Sign a Telemetry.exe for the built-in updater and write latest.json next to it.

Usage: python scripts/sign_update.py dist/Telemetry.exe 0.5.1 [dist/Telemetry-Setup.exe]
With the installer given, latest.json also carries its signed hash, which installed copies use.
The private key (64 hex characters) comes from the TELEMETRY_UPDATE_KEY environment
variable, which CI fills from the repo secret of the same name. Never commit it.

The app (src-tauri/src/updater.rs) checks this signature with the public key built into
it, so it only ever installs an exe that was signed with this key.
"""
import hashlib, json, os, sys
from pathlib import Path
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey


def payload(version: str, sha256: str) -> bytes:
    # Must match updater::payload in the app.
    return f"telemetry-update\n{version}\n{sha256}\n".encode()


def setup_payload(version: str, sha256: str) -> bytes:
    # Must match updater::setup_payload in the app.
    return f"telemetry-setup\n{version}\n{sha256}\n".encode()


def main() -> None:
    exe, version = Path(sys.argv[1]), sys.argv[2]
    key = Ed25519PrivateKey.from_private_bytes(bytes.fromhex(os.environ["TELEMETRY_UPDATE_KEY"].strip()))
    sha = hashlib.sha256(exe.read_bytes()).hexdigest()
    sig = key.sign(payload(version, sha)).hex()
    data = {"version": version, "sha256": sha, "sig": sig}
    print(f"Signed {exe.name} {version} sha256 {sha}")
    if len(sys.argv) > 3:
        setup = Path(sys.argv[3])
        ssha = hashlib.sha256(setup.read_bytes()).hexdigest()
        data["setup_sha256"] = ssha
        data["setup_sig"] = key.sign(setup_payload(version, ssha)).hex()
        print(f"Signed {setup.name} {version} sha256 {ssha}")
    out = exe.parent / "latest.json"
    out.write_text(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
