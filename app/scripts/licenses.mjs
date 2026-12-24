// Writes the notices of the third-party work inside the Windows app. Run it after changing dependencies.
import { execFileSync } from 'node:child_process';
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';

const root = join(import.meta.dirname, '../..');
const target = 'x86_64-pc-windows-msvc';
const cargo = (...args) => execFileSync('cargo', args, { cwd: root, encoding: 'utf8', maxBuffer: 1 << 28 });
const read = (path) => readFileSync(path, 'utf8').replaceAll('\r\n', '\n').trim();

const used = new Set(
  cargo('tree', '--locked', '-p', 'benchss-app', '-e', 'normal', '--target', target, '--prefix', 'none', '-f', '{p}')
    .split('\n').map((line) => line.split(' ').slice(0, 2).join(' ')),
);
const packages = JSON.parse(cargo('metadata', '--locked', '--format-version', '1', '--filter-platform', target)).packages
  .filter((p) => p.source && used.has(`${p.name} v${p.version}`))
  .map((p) => ({ ...p, folder: dirname(p.manifest_path) }));

const own = (folder) => readdirSync(folder, { withFileTypes: true })
  .filter((f) => f.isFile() && /^(licen[cs]e|copying|notice|unlicense)/i.test(f.name))
  .map((f) => read(join(folder, f.name)));
const mit = read(join(root, 'LICENSE-MIT')).split('\n').slice(4).join('\n');

// These packages are published without their license text.
function missing({ name, license, authors }) {
  const sibling = { 'alloc-stdlib': 'alloc-no-stdlib', selectors: 'cssparser' }[name];
  if (sibling) return own(packages.find((p) => p.name === sibling).folder);
  if (license === 'MIT') return [`MIT License\n\nCopyright (c) ${authors.join(', ') || `the ${name} authors`}\n\n${mit}`];
  throw new Error(`${name} (${license}) has no license text`);
}

const texts = new Map();
for (const p of packages) {
  const found = own(p.folder);
  for (const text of found.length ? found : missing(p)) {
    texts.set(text, [...(texts.get(text) ?? []), `${p.name} ${p.version}`]);
  }
}
const pieces = read(join(root, 'app/src/pieces.svg')).match(/<!--([\s\S]*?)-->/)[1].trim();
const api = join(root, 'app/node_modules/@tauri-apps/api');
const line = `\n\n${'-'.repeat(80)}\n\n`;

writeFileSync(join(root, 'app/src-tauri/THIRD-PARTY-LICENSES.txt'), [
  'Third-party work inside Benchss\n\nThe source code of each package is at the address next to it.',
  packages.map((p) => `${p.name} ${p.version} | ${p.license} | ${p.repository ?? `https://crates.io/crates/${p.name}`}`).join('\n'),
  `Chess pieces\n\n${pieces}`,
  `@tauri-apps/api\n\n${own(api).join('\n\n')}`,
  `Microsoft WebView2 loader\n\n${read(join(import.meta.dirname, 'webview2-license.txt'))}`,
  ...[...texts].map(([text, names]) => `${names.join(', ')}\n\n${text}`),
].join(line) + '\n');
