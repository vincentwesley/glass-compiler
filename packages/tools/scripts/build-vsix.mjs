#!/usr/bin/env node
// Builds the VS Code extension: bundles vscode/src/extension.ts and the LSP
// server, and packs them with the manifest, grammar and README into
// generated/pane-language-<version>.vsix, the file "Install from VSIX…" and the
// Marketplace take (a zip with two manifests of its own). No vsce: the format is
// small and this keeps the build free of its dependencies. The site serves the
// file from the playground page.
//   node packages/tools/scripts/build-vsix.mjs
import { execFileSync } from 'node:child_process';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { zip } from './zip.mjs';

const pkg = resolve(import.meta.dirname, '..');
const root = resolve(pkg, '../..');
const ext = join(pkg, 'vscode');
const out = join(pkg, 'generated');
mkdirSync(join(out, 'vsix'), { recursive: true });
const rolldown = join(root, 'node_modules/.bin/rolldown');
const bundle = (entry, file, extra = []) =>
  execFileSync(rolldown, [entry, '--format', 'cjs', '--platform', 'node', '-o', file, ...extra], { cwd: pkg, stdio: ['ignore', 'ignore', 'inherit'] });
bundle(join(ext, 'src/extension.ts'), join(out, 'vsix/extension.cjs'), ['--external', 'vscode']);
bundle(join(pkg, 'src/lsp/main.ts'), join(out, 'vsix/pane-language-server.cjs'));

const manifest = JSON.parse(readFileSync(join(ext, 'package.json'), 'utf8'));
const esc = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
const vsixmanifest = `<?xml version="1.0" encoding="utf-8"?>
<PackageManifest Version="2.0.0" xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011" xmlns:d="http://schemas.microsoft.com/developer/vsx-schema-design/2011">
  <Metadata>
    <Identity Language="en-US" Id="${esc(manifest.name)}" Version="${esc(manifest.version)}" Publisher="${esc(manifest.publisher)}" />
    <DisplayName>${esc(manifest.displayName)}</DisplayName>
    <Description xml:space="preserve">${esc(manifest.description)}</Description>
    <Tags>${esc(manifest.keywords.join(','))},__ext_pane</Tags>
    <Categories>${esc(manifest.categories.join(','))}</Categories>
    <GalleryFlags>Public</GalleryFlags>
    <Properties>
      <Property Id="Microsoft.VisualStudio.Code.Engine" Value="${esc(manifest.engines.vscode)}" />
      <Property Id="Microsoft.VisualStudio.Code.ExtensionDependencies" Value="" />
      <Property Id="Microsoft.VisualStudio.Code.ExtensionPack" Value="" />
      <Property Id="Microsoft.VisualStudio.Code.ExtensionKind" Value="workspace" />
      <Property Id="Microsoft.VisualStudio.Code.LocalizedLanguages" Value="" />
      <Property Id="Microsoft.VisualStudio.Services.Links.Source" Value="${esc(manifest.repository.url)}" />
      <Property Id="Microsoft.VisualStudio.Services.Links.Getstarted" Value="${esc(manifest.repository.url)}" />
      <Property Id="Microsoft.VisualStudio.Services.Links.GitHub" Value="${esc(manifest.repository.url)}" />
      <Property Id="Microsoft.VisualStudio.Services.Links.Learn" Value="${esc(manifest.homepage)}" />
      <Property Id="Microsoft.VisualStudio.Services.GitHubFlavoredMarkdown" Value="true" />
      <Property Id="Microsoft.VisualStudio.Services.Content.Pricing" Value="Free" />
    </Properties>
    <License>extension/LICENSE.txt</License>
  </Metadata>
  <Installation>
    <InstallationTarget Id="Microsoft.VisualStudio.Code" />
  </Installation>
  <Dependencies />
  <Assets>
    <Asset Type="Microsoft.VisualStudio.Code.Manifest" Path="extension/package.json" Addressable="true" />
    <Asset Type="Microsoft.VisualStudio.Services.Content.Details" Path="extension/README.md" Addressable="true" />
    <Asset Type="Microsoft.VisualStudio.Services.Content.License" Path="extension/LICENSE.txt" Addressable="true" />
  </Assets>
</PackageManifest>
`;
const types = `<?xml version="1.0" encoding="utf-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension=".json" ContentType="application/json" /><Default Extension=".vsixmanifest" ContentType="text/xml" /><Default Extension=".cjs" ContentType="application/javascript" /><Default Extension=".md" ContentType="text/markdown" /><Default Extension=".txt" ContentType="text/plain" /></Types>
`;
const file = (p) => new Uint8Array(readFileSync(p));
const text = (s) => new TextEncoder().encode(s);
const vsix = zip([
  ['extension.vsixmanifest', text(vsixmanifest)],
  ['[Content_Types].xml', text(types)],
  ['extension/package.json', file(join(ext, 'package.json'))],
  ['extension/README.md', file(join(ext, 'README.md'))],
  ['extension/LICENSE.txt', file(join(pkg, 'LICENSE'))],
  ['extension/language-configuration.json', file(join(ext, 'language-configuration.json'))],
  ['extension/syntaxes/pane.tmLanguage.json', file(join(ext, 'syntaxes/pane.tmLanguage.json'))],
  ['extension/dist/extension.cjs', file(join(out, 'vsix/extension.cjs'))],
  ['extension/dist/pane-language-server.cjs', file(join(out, 'vsix/pane-language-server.cjs'))],
]);
const name = `${manifest.name}-${manifest.version}.vsix`;
writeFileSync(join(out, name), vsix);
console.log(`built generated/${name} (${vsix.length.toLocaleString('en-GB')} bytes)`);
