"""Attach the signed update index to release notes without publishing extra files."""
import base64
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile


def b64(raw):
    return base64.b64encode(raw).decode("ascii")


def openssl(*args):
    return subprocess.check_output(["openssl", *args])


def main(notes, installers):
    tag = os.environ["GITHUB_REF_NAME"]
    secret = os.environ.pop("UPDATE_PRIVATE_KEY")
    with tempfile.TemporaryDirectory() as temp:
        key = Path(temp) / "key.pem"
        key.write_text(secret.strip() + "\n", encoding="ascii")
        public = openssl("pkey", "-in", key, "-pubout", "-outform", "DER")
        # DER SubjectPublicKeyInfo for an Ed25519 key contains the 32 raw bytes after this prefix.
        if len(public) != 44 or not public.startswith(bytes.fromhex("302a300506032b6570032100")):
            raise SystemExit("Expected an Ed25519 signing key.")
        if b64(public[12:]) != os.environ["UPDATE_PUBLIC_KEY"].strip():
            raise SystemExit("The signing key does not match the embedded public key.")

        def sign(path):
            return b64(openssl("pkeyutl", "-sign", "-rawin", "-inkey", key, "-in", path))

        body = notes.read_text(encoding="utf-8").strip()
        index = {
            "repository": os.environ["GITHUB_REPOSITORY"],
            "tag": tag,
            "notes": body[:2000] or tag,
            "files": [
                {
                    "name": file.name,
                    "size": file.stat().st_size,
                    "sha256": hashlib.sha256(file.read_bytes()).hexdigest(),
                    "signature": sign(file),
                }
                for file in installers
            ],
        }
        payload = Path(temp) / "index.json"
        payload.write_bytes(json.dumps(index, ensure_ascii=False, separators=(",", ":")).encode())
        envelope = b64(payload.read_bytes()) + "." + sign(payload)
        marker = f"<!-- reference-viewer-update {envelope} -->"
        notes.write_text(f"{marker}\n\n{body}\n", encoding="utf-8")


if __name__ == "__main__":
    main(Path(sys.argv[1]), [Path(arg) for arg in sys.argv[2:]])
