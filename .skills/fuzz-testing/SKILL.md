---
name: fuzz-testing
description: Exercise parsers, protocol decoders and untrusted inputs with bounded fuzz campaigns.
---
# fuzz testing

- Select a concrete input boundary and a correctness oracle such as no panic, valid output or reference equivalence.
- Use isolated harnesses with bounded input size, memory and execution time; disable network and destructive operations. Seed with representative non-sensitive fixtures.
- Prioritise text parsing, protocol decoding, extension manifests and terminal escape sequences when implemented.
- Minimize and preserve reproducible crash inputs safely; turn confirmed defects into regression tests. Follow security disclosure guidance for vulnerabilities.
- Run extended campaigns on demand or scheduled CI rather than every push. Review tools such as cargo-fuzz before adopting them.
