---
default: patch
---

# Fix RUSTSEC-2026-0620 by updating curve25519-dalek to 5.1.0

Updates the transitive `curve25519-dalek` dependency from 5.0.0 to 5.1.0 to clear the cargo-deny advisory for the AVX-512 scalar multiplication bug.
