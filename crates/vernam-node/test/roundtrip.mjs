// Plain-node test (no Electron): loads the .node, makes two ends of one pad with an
// in-memory vault, and round-trips a text envelope both ways. Run: node test/roundtrip.mjs
import { createRequire } from 'node:module';
import { randomBytes } from 'node:crypto';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import assert from 'node:assert/strict';

const v = createRequire(import.meta.url)('../index.js');

function memVault() {
  const keys = new Map();
  const counters = new Map();
  let n = 0;
  return new v.KeyVault({
    newWrapKey: () => {
      const id = `k${++n}`;
      const key = randomBytes(32);
      keys.set(id, key);
      return { id, key };
    },
    load: (id) => keys.get(id) ?? null,
    destroy: (id) => { keys.delete(id); },
    readCounter: (padId) => counters.get(padId.toString('hex')) ?? null,
    advanceCounter: (padId, value) => {
      const k = padId.toString('hex');
      counters.set(k, Math.max(counters.get(k) ?? 0, value));
    },
  });
}

const ident = (b) => { const k = Buffer.alloc(33, b); k[0] = 0x05; return k; };
const root = mkdtempSync(join(tmpdir(), 'vernam-node-'));
try {
  const padId = randomBytes(16);
  const bytes = randomBytes(8 << 20);
  const mk = (name, me, peer) =>
    v.VernamPad.create(join(root, name), padId, v.PadSource.fromBytes(Buffer.from(bytes), 'PhysicalTrng'),
      ident(me), ident(peer), memVault());
  const alice = await mk('a', 1, 2);
  const bob = await mk('b', 2, 1);
  const [ai, bi] = [await alice.info(), await bob.info()];
  assert.notEqual(ai.role, bi.role);
  assert.equal(ai.device, 0);

  const env = await alice.encryptText('hello over the pad');
  assert.ok(v.envelopePadTag(env).equals(ai.padTag));
  let kept = null;
  const got = await bob.decrypt(env, false, (o) => { kept = o.text; return true; });
  assert.equal(got.kind, 'text');
  assert.equal(got.text, 'hello over the pad');
  assert.equal(kept, 'hello over the pad');
  assert.equal(got.ownParty, false);
  assert.equal(got.senderDevice, 0);
  await assert.rejects(bob.decrypt(env), /PadError::/); // replay

  await assert.rejects(bob.decrypt(await bob.encryptText('own')), /PadError::/); // own lane, not the peer's
  const reply = await alice.decrypt(await bob.encryptText('second'));
  assert.equal(reply.text, 'second');

  const b = await alice.budget();
  assert.ok(b.textMessagesLeft > 0);
  console.log('ok vernam-node roundtrip', { role: ai.role, textMessagesLeft: b.textMessagesLeft });
} finally {
  rmSync(root, { recursive: true, force: true });
}
