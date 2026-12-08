# H07 — WebView runtime, startup and bundle
Depends: H06. Break down memory (host, web, network, GPU, sandbox, JS heap, DOM) and startup (bare Wry vs React vs CodeMirror vs workbench) on the current build; lazy-load non-essential panels and services; trim the critical path and bundle. Sandbox, CSP and native dialogs stay on.
