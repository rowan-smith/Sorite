# SQL analysis comparison harness

Advisory measurements behind the SQL parser decision. Run `./run.sh`. The
method, the results and the decision are in
`docs/docs/roadmap/language-extensions-inspectors.md` (section "SQL analyser
evidence").

This crate is its own workspace and is excluded from the product workspace,
so sqlparser and tree-sitter-sequel never enter a product build. CI does not
build it. Figures depend on the machine; record the environment with them.
