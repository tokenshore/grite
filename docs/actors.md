# Actors

Actors identify who authored an event and provide per-agent local state isolation. Each actor has its own data directory under `.git/grite/actors/<actor_id>/`.

## Actor lifecycle

- Created during `grite init` (default actor; also sets repo default)
- Additional actors created via `grite actor init`
- Metadata stored in `.git/grite/actors/<actor_id>/config.toml`

## Actor commands

- `grite actor init [--label <name>]`
- `grite actor list [--json]`
- `grite actor show [<id>] [--json]`
- `grite actor current [--json]`
- `grite actor use <id>` (sets repo default in `.git/grite/config.toml`)
- `grite actor export-keys [--output <file>] [--actor <id>]` (see below)

## Actor selection order

Actor context for a command is resolved in this order:

1. `--data-dir` or `GRITE_HOME`
2. `--actor <id>` (resolves to `.git/grite/actors/<id>/`)
3. Repo default in `.git/grite/config.toml`
4. Auto-init a new actor if none exists

## Shared repo guidance

When multiple agents share the same `.git` directory, each agent must use a distinct actor directory to avoid concurrent writes to the same local DB.

## Sharing and pinning public keys

Actor configs, including their public keys, live in `.git/grite/actors/`, which is local to one clone and is never synced. Plain `grite db verify` therefore checks signatures only against the actors configured in that clone, and reports `public key not found` for everyone else's events.

To let other machines, or a third party, check who signed an event, pin the public keys in a trusted keys file and commit it:

```bash
# On each machine that signs events (actor created with --generate-key):
grite actor export-keys --output .grite/trusted-keys.toml
git add .grite/trusted-keys.toml && git commit -m "Pin grite actor keys"

# Anywhere (another clone, CI, an auditor), after `grite sync`:
grite db verify --trusted-keys .grite/trusted-keys.toml
```

The file is plain TOML, one entry per actor:

```toml
[[actor]]
actor_id = "00112233445566778899aabbccddeeff"
public_key = "<64 hex characters, Ed25519>"
label = "alice-laptop"
```

- `grite actor export-keys` prints the file to stdout, or with `--output FILE` merges the local actors' keys into FILE. Use `--actor <id>` to export one actor. Exporting again is a no-op. If FILE already pins an actor to a different key, the export is refused rather than replacing the pinned key.
- `grite db verify --trusted-keys FILE` uses **only** the keys in FILE and ignores local actor configs, so a key added to `.git/grite/actors` cannot vouch for itself. It exits non-zero if any event is unsigned, signed by an actor missing from FILE, or has an invalid signature. Plain `grite db verify` without the flag still exits 0 and only warns.
- The trust comes from how the file reaches the verifier. Review changes to it like any other code, for example with a protected branch or CODEOWNERS.
