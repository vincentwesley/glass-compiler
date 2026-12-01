# Needs Vin

Steps only the repository owner can take. Everything works without them unless
an item says otherwise. Newest first.

## Required

_Nothing is required right now._ The restructure keeps the repo name, the Pages
source (GitHub Actions) and every existing URL, so the site keeps deploying as
before.

## Recommended

1. **Branch protection check names changed (only if you use branch protection).**
   The single `CI` workflow became one workflow per package. If `main` requires the
   old status check **"Typecheck, lint, test, build"**, replace it:
   - Go to https://github.com/vincentwesley/glass-compiler/settings/branches.
   - Edit the rule for `main`.
   - Under "Require status checks", remove "Typecheck, lint, test, build" and
     add **"Glass Compiler"**, **"glass-ui"**, **"Glass Wasm"**, **"Small C"**,
     **"Glass Console"**, **"Glass Kernel"**, **"Glass Language Tools"** and **"Hub and site"** (one per package workflow).

   Path filters mean a check only appears when its package changed, so mark them
   required only if you are happy for docs-only PRs to show them as "expected".

## Optional

1. **A custom domain for the series** (for example `glass.vwesley.dev`). This is
   not needed and is not planned. If you ever want it, the hub could live at `/`
   and the compiler at `/compiler/`. Steps:
   1. Add a DNS `CNAME` record from `glass.vwesley.dev` to
      `vincentwesley.github.io`.
   2. In https://github.com/vincentwesley/glass-compiler/settings/pages, set
      **Custom domain** to `glass.vwesley.dev` and tick **Enforce HTTPS**.
   3. Tell a session to switch `SITE.base` in `site.config.mjs` and add redirect
      pages.

   The old `vincentwesley.github.io/glass-compiler/` URL redirects to a custom
   domain automatically, but share links' `#code=` fragments survive only on the
   same path.
2. **Do not rename the repository.** GitHub does not redirect Pages project sites
   after a rename, so every existing link would break (docs/DECISIONS.md S2).

## Later milestones (heads-up, nothing to do yet)

- **M7 Language Tools (optional, whenever you like):** the extension is built
  (`packages/tools/generated/pane-language-1.0.0.vsix`, also downloadable from
  https://vincentwesley.github.io/glass-compiler/tools/ and kept as the
  `pane-language-vsix` artifact of each CI run). Listing it needs your accounts:
  1. **Try it once in VS Code** (the session cannot run VS Code): Extensions,
     the "…" menu, **Install from VSIX…**, pick the file, open a `.pane` file.
     Errors should appear as you type, and F12, F2 and Shift+Alt+F should work.
  2. **Visual Studio Marketplace:** create a publisher at
     https://marketplace.visualstudio.com/manage/createpublisher. If its ID is
     not `vins-atelier`, change `"publisher"` in `packages/tools/vscode/package.json`.
     Then, with a personal access token (scope *Marketplace: Manage*) from
     https://dev.azure.com: `npx @vscode/vsce publish --packagePath packages/tools/generated/pane-language-1.0.0.vsix -p <token>`.
  3. **Open VSX** (VSCodium, Cursor and others): sign in at https://open-vsx.org,
     create the namespace with `npx ovsx create-namespace <publisher> -p <token>`,
     then `npx ovsx publish packages/tools/generated/pane-language-1.0.0.vsix -p <token>`.
  Keep both tokens out of the repository; if you want CI to publish, store them
  as Actions secrets and say so, and a session will add a manual-dispatch job.
