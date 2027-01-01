import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import ts from 'typescript';

const source = fileURLToPath(new URL('../src/', import.meta.url));
const defensive = /请勿|切勿|不要|禁止|不得|严禁|务必|无法|不能|不会|不可|不支持|不允许|避免|以免|谨防|请核实|请注意|可能会出错|自行承担|不建议|不代表|不受影响|不再|不必|不应|请先核对|\b(?:can't|cannot|must not|do not|never|don't|should not)\s/iu;
let checked = 0;

function check(value, location) {
  if (!value?.trim()) return;
  checked++;
  const match = value.match(defensive);
  if (!match) return;
  console.error(`${location()} 出现“${match[0]}”。请说明当前状态和接下来可以做的事。`);
  process.exitCode = 1;
}

const backend = fileURLToPath(new URL('../../backend-rs/src/', import.meta.url));
for (const file of readdirSync(backend, { recursive: true })) {
  if (!/^(?:(?:routes|services|db|executor)[/\\].+|error)\.(rs|py)$/.test(file)) continue;
  if (/(?:^|[/\\])tests?(?:[/\\]|\.)/.test(file)) continue;
  const lines = readFileSync(join(backend, file), 'utf8').split('\n');
  let testModule = false;
  for (const [index, line] of lines.entries()) {
    if (/^mod tests\s*\{/.test(line)) testModule = true;
    if (testModule) {
      if (/^}/.test(line)) testModule = false;
      continue;
    }
    if (/^\s*(?:\/\/|#)/.test(line)) continue;
    for (const [literal] of line.matchAll(/"(?:[^"\\]|\\.)*"/g)) {
      if (/\p{Script=Han}/u.test(literal)) {
        check(literal, () => `backend-rs/src/${file}:${index + 1}`);
      }
    }
  }
}

for (const file of readdirSync(source, { recursive: true })) {
  if (!/\.tsx?$/.test(file) || /\.test\.|\.d\.ts$|^api-types[/\\]/.test(file)) continue;
  const tree = ts.createSourceFile(file, readFileSync(join(source, file), 'utf8'), ts.ScriptTarget.Latest);
  function visit(node) {
    if (ts.isStringLiteralLike(node) || ts.isJsxText(node) || ts.isTemplateLiteralToken(node)) {
      check(node.text, () => `src/${file}:${tree.getLineAndCharacterOfPosition(node.getStart(tree)).line + 1}`);
    }
    ts.forEachChild(node, visit);
  }
  visit(tree);
}

const english = JSON.parse(readFileSync(join(source, "i18n/en.json"), "utf8"));
for (const [label, value] of Object.entries(english)) {
  check(value, () => "src/i18n/en.json " + label);
}

const spec = JSON.parse(readFileSync(new URL('../../backend-rs/openapi.json', import.meta.url), 'utf8'));
function checkDocs(value, path) {
  if (value && typeof value === 'object') {
    for (const [key, child] of Object.entries(value)) {
      if (['description', 'summary', 'title'].includes(key) && typeof child === 'string') {
        check(child, () => `${path}.${key}`);
      } else checkDocs(child, `${path}.${key}`);
    }
  }
}
checkDocs(spec, 'openapi.json');
if (!process.exitCode) console.log(`Checked ${checked} source strings and API labels.`);
