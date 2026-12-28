# Supplemental third-party texts

Several crates omit the parent repository's licence files from the Cargo archive.
The index maps exact package versions to those upstream files, pinned by commit.
The data was fetched from GitHub and verified against the Git blob IDs. Filenames
use their first twelve hex digits. Local copies normalize line endings and trim
trailing whitespace. The three SPDX entries are reference texts. A generic text
without the original project attribution still needs review.

Packages include these supplements and the notices found in local
Cargo sources. A new dependency without a text appears in the package report.
`python3 tools/notices/list.py` writes [THIRD-PARTY.md](../../THIRD-PARTY.md).
