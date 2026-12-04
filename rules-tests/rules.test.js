// Runs inside `firebase emulators:exec` (see package.json): offline, demo- project only.
const { test, before, after, beforeEach } = require('node:test');
const fs = require('node:fs');
const path = require('node:path');
const {
  initializeTestEnvironment,
  assertSucceeds,
  assertFails,
} = require('@firebase/rules-unit-testing');
const {
  doc,
  getDoc,
  setDoc,
  updateDoc,
  deleteDoc,
  deleteField,
  serverTimestamp,
  Timestamp,
  collection,
  getDocs,
  query,
  orderBy,
} = require('firebase/firestore');

let env;

before(async () => {
  const [host, port] = (process.env.FIRESTORE_EMULATOR_HOST || '127.0.0.1:8186').split(':');
  env = await initializeTestEnvironment({
    projectId: 'demo-aurachat',
    firestore: {
      rules: fs.readFileSync(path.join(__dirname, '..', 'firestore.rules'), 'utf8'),
      host,
      port: Number(port),
    },
  });
});

after(async () => env && env.cleanup());

beforeEach(async () => env.clearFirestore());

const alice = () => env.authenticatedContext('alice').firestore();
const bob = () => env.authenticatedContext('bob').firestore();
const anonymous = () => env.unauthenticatedContext().firestore();
const seed = (docPath, data) =>
  env.withSecurityRulesDisabled((context) => setDoc(doc(context.firestore(), docPath), data));

const chat = 'users/alice/conversations/c1';
// A client clock pushed ahead of the server: it can never equal the stored server time, so the field always changes.
const clientTime = () => Timestamp.fromMillis(Date.now() + 3_600_000);
const lock = { device: 'pc-'.padEnd(72, 'x'), epoch: 1, from: 400, count: 900, at: 1_700_000_000_000 };
const metadata = (extra = {}) => ({
  project_id: null,
  agent_id: 'rodrigo',
  type: 'chat',
  linked_from: null,
  title: 'Prezzi',
  title_state: 'final',
  model: 'gpt',
  created_at: 1,
  updated_at: 2,
  message_count: 2,
  context_tokens: 10,
  usage: null,
  epoch: 0,
  rewritten_from: null,
  writer_device: 'pc-1',
  deleted_at: null,
  synced_at: serverTimestamp(),
  ...extra,
});

test('only the owner reads and writes anything under users/{uid}', async () => {
  await seed(chat, { message_count: 0 });
  await seed('users/alice/devices/pc-1', { name: 'PC' });
  await assertSucceeds(getDoc(doc(alice(), chat)));
  await assertSucceeds(getDoc(doc(alice(), 'users/alice/devices/pc-1')));
  await assertSucceeds(setDoc(doc(alice(), 'users/alice/devices/pc-1/requests/r1'), { action: 'chat' }));
  await assertSucceeds(setDoc(doc(alice(), 'users/alice/phones/p1'), { fid: 'f' }));
  await assertSucceeds(setDoc(doc(alice(), 'users/alice/some_future_collection/x'), { any: 1 }));
  await assertFails(getDoc(doc(bob(), chat)));
  await assertFails(getDoc(doc(bob(), 'users/alice/devices/pc-1')));
  await assertFails(setDoc(doc(bob(), 'users/alice/devices/pc-1/requests/r2'), { action: 'chat' }));
  await assertFails(getDoc(doc(bob(), 'users/alice')));
  await assertFails(getDoc(doc(anonymous(), chat)));
  await assertFails(setDoc(doc(anonymous(), 'users/alice/notifications/n1'), { kind: 'chat' }));
});

test('the v3 marker cannot be removed or extended, only replaced by a rollback', async () => {
  const user = doc(alice(), 'users/alice');
  await assertSucceeds(setDoc(user, { tree: { schema_version: 3 }, config: { theme: 'dark' } }));
  await assertSucceeds(updateDoc(user, { config: { theme: 'light' } }));
  await assertFails(updateDoc(user, { tree: deleteField() }));
  await assertFails(updateDoc(user, { tree: { schema_version: 3, projects: {} } }));
  await assertFails(setDoc(user, { config: {} }));
  // Rollback restores the v2 index from the backup.
  await assertSucceeds(updateDoc(user, { tree: { schema_version: 2, projects: {}, project_order: [] } }));
  await assertSucceeds(updateDoc(user, { tree: { schema_version: 3 } }));
});

test('complete conversation writes need server synced_at and typed fields', async () => {
  const ref = doc(alice(), chat);
  await assertSucceeds(setDoc(ref, metadata()));
  await assertFails(setDoc(ref, metadata({ synced_at: clientTime() })));
  await assertFails(setDoc(ref, metadata({ message_count: '2' })));
  await assertFails(setDoc(ref, metadata({ epoch: -1 })));
  await assertFails(setDoc(ref, metadata({ writer_device: 'x'.repeat(129) })));
  await assertSucceeds(setDoc(ref, metadata({ project_id: 'p', origin: 'agent', task_id: 't' })));
  await assertFails(updateDoc(ref, { origin: 'invalid' }));
  await assertFails(updateDoc(ref, { task_id: 7 }));
  await assertSucceeds(setDoc(ref, metadata({ type: 'team_management', agent_id: null })));
  await assertSucceeds(updateDoc(ref, { deleted_at: 5 }));
  await assertSucceeds(deleteDoc(ref));
});

test('the rewrite lock is validated and a guard moves synced_at to the server time', async () => {
  const ref = doc(alice(), chat);
  await assertSucceeds(setDoc(ref, metadata()));
  await assertSucceeds(updateDoc(ref, { writing: lock, synced_at: serverTimestamp() }));
  await assertFails(updateDoc(ref, { writing: { ...lock, at: 2 } }));
  await assertFails(updateDoc(ref, { writing: { ...lock, device: 'x'.repeat(129) }, synced_at: serverTimestamp() }));
  await assertSucceeds(updateDoc(ref, { writing: { ...lock, device: 'x'.repeat(128) }, synced_at: serverTimestamp() }));
  const { count, ...missing } = lock;
  await assertFails(updateDoc(ref, { writing: missing, synced_at: serverTimestamp() }));
  await assertFails(updateDoc(ref, { writing: { ...lock, extra: 1 }, synced_at: serverTimestamp() }));
  await assertFails(updateDoc(ref, { writing: { ...lock, from: '1' }, synced_at: serverTimestamp() }));
  // The final metadata write lists `writing` in its mask and removes it.
  await assertSucceeds(updateDoc(ref, { ...metadata({ message_count: 900, epoch: 1 }), writing: deleteField() }));
  // A new chat too large for one commit starts with a guard-only document.
  await assertSucceeds(setDoc(doc(alice(), 'users/alice/conversations/c2'), { writing: lock, synced_at: serverTimestamp() }));
});

test('documents written by v2 stay writable: only changed fields are validated', async () => {
  await seed(chat, { title: 'Vecchia', created_at: '2024-01-01', message_count: 3 });
  const ref = doc(alice(), chat);
  await assertSucceeds(updateDoc(ref, { project_id: 'p1', epoch: 0, synced_at: serverTimestamp() }));
  await assertFails(updateDoc(ref, { created_at: 'oggi' }));
});

test('messages carry sequence and epoch, and live under m{seq:012}', async () => {
  const messages = `${chat}/messages`;
  await assertSucceeds(setDoc(doc(alice(), `${messages}/m000000000003`), { sequence: 3, epoch: 1, role: 'user', content: 'ciao' }));
  await assertSucceeds(setDoc(doc(alice(), `${messages}/m000000000004`), { sequence: 4, role: 'assistant', content: 'v2' }));
  await assertFails(setDoc(doc(alice(), `${messages}/m000000000005`), { sequence: 6, epoch: 0 }));
  await assertFails(setDoc(doc(alice(), `${messages}/m5`), { sequence: 5, epoch: 0 }));
  await assertFails(setDoc(doc(alice(), `${messages}/m000000000005`), { epoch: 0 }));
  await assertFails(setDoc(doc(alice(), `${messages}/m000000000005`), { sequence: 5, epoch: '1' }));
  await assertSucceeds(setDoc(doc(alice(), `${messages}/m000000000006`), { sequence: 6, epoch: 2, chunked: true, part_count: 2 }));
  await assertSucceeds(setDoc(doc(alice(), `${messages}/m000000000006/parts/p000001`), { data: '{"role"' }));
  await assertFails(setDoc(doc(alice(), `${messages}/m000000000006/parts/p000002`), { data: 1 }));
  await assertFails(setDoc(doc(alice(), `${messages}/m000000000006/parts/p000002`), { data: 'x', extra: true }));
  await assertFails(setDoc(doc(alice(), `${messages}/m000000000006/parts/x`), { data: 'x' }));
  await assertSucceeds(getDocs(query(collection(alice(), messages), orderBy('sequence'))));
  await assertFails(getDocs(query(collection(bob(), messages), orderBy('sequence'))));
  await assertSucceeds(deleteDoc(doc(alice(), `${messages}/m000000000003`)));
});

test('projects and agent identities are validated', async () => {
  const project = doc(alice(), 'users/alice/projects/p1');
  const projectData = {
    name: 'AuraChat',
    folders_by_device: { 'pc-1': ['C:\\repo'] },
    repo_origins: ['github.com/x/y'],
    order: 0,
    created_at: 1,
    updated_at: 1,
    deleted_at: null,
    synced_at: serverTimestamp(),
  };
  await assertSucceeds(setDoc(project, projectData));
  await assertFails(setDoc(project, { ...projectData, name: 7 }));
  await assertFails(setDoc(project, { ...projectData, synced_at: clientTime() }));
  await assertSucceeds(deleteDoc(project));

  const agent = doc(alice(), 'users/alice/agents/rodrigo');
  const agentData = {
    name: 'Rodrigo',
    role: 'Project manager',
    avatar_text: 'RO',
    avatar_color: '#3F7BE0',
    reports_to: null,
    state: 'active',
    position: 0,
    last_used_at: 0,
    created_at: 1,
    updated_at: 1,
    deleted_at: null,
    synced_at: serverTimestamp(),
  };
  await assertSucceeds(setDoc(agent, agentData));
  await assertFails(setDoc(agent, { ...agentData, avatar_text: 'x'.repeat(33) }));
  await assertFails(setDoc(agent, { ...agentData, name: null }));
  await assertSucceeds(updateDoc(agent, { activity: { kind: 'working' }, synced_at: serverTimestamp() }));
  await assertFails(getDoc(doc(bob(), 'users/alice/agents/rodrigo')));
});
