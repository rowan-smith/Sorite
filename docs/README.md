# Documentation website

Docusaurus 3.10.2; Node.js 22 LTS for CI.

```sh
cd docs
npm install
npm start
npm run build
```

Source pages live in docs/docs/ relative to repository root; accepted decisions belong in docs/docs/adr/. Generated output stays in docs/build/ and is ignored by Git.

GitHub Actions builds on every push to main and publishes only docs/build as a Pages artifact. No generated files or deployment branch are committed. Enable Settings > Pages > Source > GitHub Actions once, then run the Documentation workflow manually if needed.

Site: https://rowan-smith.github.io/legendary-rotary-phone/

Commit docs/package-lock.json after a verified installation; CI uses npm ci when it exists and npm install otherwise.
