// Static checks of ../firestore.rules that need no emulator: run with `node check-rules.js`.
const fs = require('node:fs');
const path = require('node:path');
const assert = require('node:assert/strict');

const source = fs.readFileSync(path.join(__dirname, '..', 'firestore.rules'), 'utf8');
const code = source.replace(/\/\/.*$/gm, '').replace(/'(?:[^'\\]|\\.)*'/g, "''");

assert.match(source, /^rules_version = '2';/m, 'rules_version 2 is required for recursive wildcards');
let depth = 0;
for (const char of code) {
  if (char === '{') depth++;
  if (char === '}') depth--;
  assert.ok(depth >= 0, 'unbalanced braces');
}
assert.equal(depth, 0, 'unbalanced braces');
for (const level of [/\(/g, /\)/g]) assert.ok(code.match(level));
assert.equal(code.match(/\(/g).length, code.match(/\)/g).length, 'unbalanced parentheses');

const allows = source.match(/allow [^;]+;/gs);
assert.ok(allows.length >= 10);
for (const allow of allows) {
  assert.match(allow, /\bowner\(uid\)/, `every allow is owner-only: ${allow}`);
  assert.doesNotMatch(allow, /if\s+true\b/, 'no public access');
}
for (const match of [
  '/users/{uid}',
  '/users/{uid}/{collection}/{document=**}',
  '/users/{uid}/projects/{project}',
  '/users/{uid}/agents/{agent}',
  '/users/{uid}/conversations/{chat}',
  '/messages/{message}',
  '/parts/{part}',
]) {
  assert.ok(source.includes(`match ${match} {`), `missing match ${match}`);
}
assert.match(source, /!\(collection in \['conversations', 'projects', 'agents'\]\)/, 'validated collections are excluded from the relay wildcard');
for (const field of ['device', 'epoch', 'from', 'count', 'at']) assert.ok(source.includes(`w.${field} is`), `writing.${field} is typed`);
assert.match(source, /w\.device\.size\(\) <= 128/);
assert.match(source, /d\.synced_at == request\.time/);
console.log('firestore.rules static check: ok');
