# The Glass series: notes for Claude

This repo is the home of the Glass series ("computers you can see through"): one
npm workspace per member plus a shared debugger kit and a hub site, deployed as
one static site to GitHub Pages under `/glass-compiler/`. When resuming, read in
this order:

1. `docs/next-session.md`
2. `docs/HANDOVER.md`
3. `docs/PLAN.md`
4. `docs/DECISIONS.md` (series, S1…)
5. `docs/ACCEPTANCE.md`

Owner-wide rules (house style, brand and credits, verification tiers, autonomy)
are in `docs/HOUSE-RULES.md`. The house kit is vendored in `vendor/house/`, and
the `design-review`, `visual-check` and `ship-batch` skills in `.claude/skills/`.
Anything that needs the owner goes in `docs/NEEDS-VIN.md`.

## Commands (from the repo root)

- `npm ci --ignore-scripts`: install. Never run install scripts.
- `npm run dev`: Glass Compiler dev server at `/glass-compiler/`.
- `npm run verify`: typecheck, lint, unit tests and build for every package,
  then assemble `_site/`. Run before every push.
- `npm run verify -w @glass/<pkg>`: one package.
- `npm run check:site`: CSP, credits, links and same-origin check of `_site/`.
- `npm run test:e2e`: Playwright + axe for every package. **Never** run
  `playwright install` in a cloud session. If the pre-installed Chromium build
  differs from the one this Playwright version expects, point at it with
  `PW_CHROMIUM_PATH=/opt/pw-browsers/chromium-<build>/chrome-linux64/chrome`.
- `npm run acceptance`: everything in docs/ACCEPTANCE.md.
- `node scripts/record-results.mjs <member>`: re-record the results the hub
  shows. Never edit `results.json` by hand.
- Rust (Glass Wasm, Glass Console, Glass Kernel): `git submodule update --init --recursive --depth 1` once
  for the testsuites (WebAssembly and its threads proposal, c-testsuite, CHIP-8, riscv-tests), then `cargo test -p glass-wasm`, `npm run spec -w @glass/wasm`,
  `cargo fmt --check -p glass-wasm` and
  `cargo clippy -p glass-wasm --all-targets -- -D warnings`; the JIT (x86-64
  Linux): `cargo run --release -p glass-wasm -- spec packages/wasm/spec/test/core --jit`
  and `-- bench`. The toolchain is
  pinned in `rust-toolchain.toml`. The page loads the VM built for
  `wasm32-unknown-unknown` (`npm run build:wasm -w @glass/wasm`).

## Layout

- `site.config.mjs`: every page's path and status. Glass Compiler stays at the
  site root (`path: ''`) so its old links work.
- `packages/glass-ui/`: shared kit (dom, Store, Highlighter, Stepper, tour,
  theme, styles, brand, credits, the `glass-pages` Vite plugin and shared
  `public/`).
- `packages/compiler/`: Glass Compiler. `src/lang/` has no DOM imports.
- `packages/wasm/`: Glass Wasm. `crate/` is the Rust VM (no dependencies),
  `spec/` the testsuite submodule, `threads/` the threads proposal's (only
  `test/core/threads` is graded), and `src/` the debugger page.
- `packages/small-c/`: Small C. `src/lang/` is the compiler (no DOM imports),
  `libc.ts` the C library in C, `testsuite/` the c-testsuite submodule.
  `npm run testsuite -w @glass/small-c` grades it.
- `packages/wasm-encode/`: the WebAssembly encoder shared by both compilers.
- `packages/console/`: Glass Console. `crate/` is the Rust machines (`chip8.rs`,
  `gb/`), `chip8-test-suite/` the CHIP-8 test ROM submodule, `gb-test-roms/` the
  git-ignored Game Boy test ROMs (`scripts/fetch-gb-tests.mjs`); both are test
  time only, never shipped. `public/roms/` and `public/gb/` hold the bundled,
  freely licensed programs. `npm run grade -w @glass/console` and
  `node packages/console/scripts/grade-gb.mjs` grade it. The Game Boy page is
  `gameboy/index.html`.
- `packages/kernel/`: Glass Kernel. `crate/` is the RISC-V machine (`rv/`) and
  its ELF loader, `riscv-tests/` the test submodule (with nested `env`; test
  time only), `programs/` the demo programs in assembly, assembled into
  `public/programs/` by `npm run programs -w @glass/kernel` (needs clang and
  lld). `npm run grade -w @glass/kernel` grades it. `os/` is Glass OS (the
  kernel and programs in C, `os/wasm` Glass Wasm for RISC-V), built into the
  committed `public/os/` by `node packages/kernel/scripts/build-os.mjs` (needs
  clang, lld and `rustup target add riscv32im-unknown-none-elf`).
- `packages/tools/`: Glass Language Tools. `src/service/` is the language
  service (resilient parser, resolver, formatter), `src/lsp/` the LSP server
  (`npm run server -w @glass/tools` bundles it), `vscode/` the extension
  (`npm run vsix -w @glass/tools`), `tests/lsp/` the known-answer sessions
  (`npm run grade -w @glass/tools`).
- `packages/hub/`: the series site, rendered from data at build time.
- `scripts/`: site assembly, site checks, the static server and the results
  recorder.

## Rules

- Keep every page's CSP strict: no inline scripts or styles, no third-party
  hosts, no `eval` or `new Function`. Only pages that run WebAssembly may add
  `'wasm-unsafe-eval'`, and only Small C `worker-src 'self'` (DECISIONS S8).
- Dark theme is the default on `:root`; light only via `data-theme="light"`.
- Colours: bg `#11150e`, accent `#4fe0a0`, peach `#e9a07f`, lavender `#a996e0`
  (as tokens). Fonts: Space Grotesk, Inter, Silkscreen (labels only), JetBrains
  Mono, all from `@fontsource`.
- Square corners, pixel-frame cards, offset-shadow buttons. All motion respects
  `prefers-reduced-motion`.
- Every page ends with the credits card (`<!-- glass:credits project="…" -->`).
- Never break `/glass-compiler/` or its `#code=` share links.
- Commit as `vincentwesley <221810966+vincentwesley@users.noreply.github.com>`.
- GitHub Actions stay pinned to commit SHAs with least-privilege permissions.
  One CI workflow per package, filtered by path.
- Update `docs/HANDOVER.md` and `docs/next-session.md` after each milestone.

## Progress notes (every session)

Before a session ends, update `docs/next-session.md`. Both of Vin's Claude accounts start from it, and his project tracker is synced from it each day. Keep a `## Status` section at the top of that file with these five lines, current and short:

- Status: one of Next, Planning, Building, In review, Shipped, Paused
- Updated: the date (YYYY-MM-DD)
- This session: what changed
- Next step: the single next thing to do
- Waiting on Vin: anything only Vin can do, or "nothing"

At the end of every session, before reporting, update this project's row in its source tab of Vin's Projects (Focus Projects, Autopilot Projects or IRL & Robotics): status, next step, open PRs and progress toward Done when. Never edit the Now or Shipped & Upkeep tabs.

Commit it with the session's work. Skip this only when the session changed nothing.

## Done when

Each Glass package in this repo has its own finish line:

- **Glass Compiler (LEARN-07):** Live on GitHub Pages where you can type a program and step through tokens, syntax tree, bytecode and the VM, with a README.
- **Glass Console (LEARN-15):** The Game Boy emulator is live in the browser with the glass debugger, passing the Blargg, Mooneye and acid2 suites, with the pass counts in the README.
- **Glass Kernel (LEARN-26):** Live on the Glass series hub with the RISC-V machine running Glass OS in the browser, riscv-tests and systest passing in CI, and the scheduler, paging and syscall views working.
- **Glass Language Tools (TOOL-24):** The Pane VS Code extension is installable (Marketplace, Open VSX or the .vsix on the page) with highlighting, errors, hover and go-to-definition, the playground is live on the Glass hub, and the known-answer tests pass.
- **Glass Wasm (LEARN-28):** The playground is live and the VM passes the full WebAssembly spec test suite in CI, with the pass count in the README.
- **Small C (LEARN-29):** The compiler is live in the browser showing tokens, syntax tree and generated Wasm, and passes c-testsuite in CI with the count in the README.

Once a package meets its line, that package is finished: don't add features or polish, only fix real bugs.

## Safety and quality (every session)

Vin's first priority is that this project never gets him into security or legal trouble. Quality comes next. Take the time and add the free tools you need; ask before anything that costs money.

- **Secrets:** never commit keys, tokens, passwords or personal data. Use environment variables or Worker secrets, keep `.env*` and `.dev.vars` in `.gitignore`, and give `.env.example` names only. If a secret was ever committed, treat it as leaked: flag it for rotation, don't just delete the line.
- **Licences:** before adding any dependency, font, image, icon, sound, model, dataset or API, check its licence allows this use (including commercial use and redistribution in a public repo). Record what you add and its licence in `THIRD_PARTY_NOTICES.md`. Never copy code from somewhere without a compatible licence.
- **API and data terms:** read and follow each service's terms of use: rate limits, caching limits, required attribution, and whether public or commercial use is allowed. No scraping a site whose terms or robots.txt forbid it. Keep API keys server-side, and put rate limits and an origin allow-list on any proxy or Worker so it can't be abused or run up costs.
- **Personal data:** collect none unless the feature needs it, keep it on the user's device where possible, and add a short privacy note (what is collected, where it goes, how to delete it) to any app or extension that handles user data. Keep Singapore's PDPA in mind; browser extensions also need a privacy policy for store listings.
- **Trademarks and copyright:** don't use other companies' logos, names, characters, art or music unless clearly allowed. Fan projects carry a "not affiliated with or endorsed by" disclaimer and use no official assets.
- **Dependencies and CI:** prefer small, well-maintained, widely used packages; keep them patched (`npm audit`, `cargo audit`, Dependabot). Pin GitHub Actions to commit SHAs with least-privilege `permissions:` and never use `pull_request_target`. Extensions request the narrowest permissions that work.
- **Git identity:** commit and push only as `vincentwesley <221810966+vincentwesley@users.noreply.github.com>`, never as Claude or any other name. In a fresh environment, pass it on each commit (`git -c user.name=vincentwesley -c user.email=221810966+vincentwesley@users.noreply.github.com commit ...`) or set it in the repo before the first commit, and check `git log -1 --format="%an <%ae>"` before pushing. CI rejects any other identity.
- **When unsure:** don't guess on anything risky. Add it to `docs/next-session.md` under "Waiting on Vin" with what could go wrong and what you recommend, and carry on with the safe parts.
- **Design:** the shared palette, fonts and starter styles (`vincentwesley/house`) are a reference, not a rule. Adapt or drop fonts, colours and layout when another choice serves this project better; keep accessibility (contrast, reduced motion, keyboard use) either way.
