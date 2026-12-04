// Pure helpers of agent-kit.js: monogram graphemes, hex parsing, prototype gradient and status lines.
const assert = require('node:assert/strict');
const path = require('node:path');
const kit = require(path.join(__dirname, '..', 'ui', 'agent-kit.js'));

assert.equal(kit.agentMonogram('Rodrigo'), 'Ro');
assert.equal(kit.agentMonogram('👩🏽‍💻🚀x'), '👩🏽‍💻🚀', 'an emoji with modifiers and joiners is one grapheme');
assert.equal(kit.agentGraphemes('e\u0301b').length, 2, 'combining accents stay on their letter');
assert.equal(kit.agentDefaultMonogram('  lia'), 'L');
assert.equal(kit.agentDefaultMonogram(''), '?');

assert.equal(kit.parseAgentColor('#2fa79a'), '#2FA79A');
assert.equal(kit.parseAgentColor('abc'), '#AABBCC');
assert.equal(kit.parseAgentColor(' #8B3FE0 '), '#8B3FE0');
for (const bad of ['', '#12', '#12345', 'ggg', '#1234567', null]) assert.equal(kit.parseAgentColor(bad), null, String(bad));

// Prototype: mix 45% toward white at 0, base at 50%, 45% toward black at 100%.
assert.equal(kit.agentGradient('#8B3FE0'), 'radial-gradient(circle at 30% 25%,#bf95ee 0,#8B3FE0 50%,#4c237b 100%)');
assert.equal(kit.agentGradient('not a colour'), kit.agentGradient('#8B3FE0'));

assert.equal(kit.AGENT_SWATCHES.length, 12);
assert.deepEqual(kit.agentSwatch('#2fa79a'), ['teal', '#2FA79A']);
assert.equal(kit.agentSwatch('#123456'), null);

const active = activity => ({state:'active', activity});
assert.equal(kit.agentPresence({kind:'typing'}), 'on');
assert.equal(kit.agentPresence({kind:'working'}), 'on');
assert.equal(kit.agentPresence({kind:'waiting'}), 'wait');
assert.equal(kit.agentPresence({kind:'queued'}), '');
assert.deepEqual(kit.agentStatus(active({kind:'working', step:3, steps:7})), {tone:'accent', dots:true, text:'sta lavorando · passo 3 di 7'});
assert.deepEqual(kit.agentStatus(active({kind:'queued', queued:2})), {tone:'muted', glyph:'clock', text:'in coda · 2 attività'});
assert.equal(kit.agentStatus(active({kind:'waiting', reason:'2 domande sulla palette'})).text, 'ti aspetta · 2 domande sulla palette');
assert.equal(kit.agentStatus(active({kind:'blocked', reason:'credito DeepSeek esaurito'})).tone, 'danger');
assert.equal(kit.agentStatus({state:'paused', activity:{kind:'paused'}}).glyph, 'pause');
assert.equal(kit.agentStatus(active({kind:'idle'})), null);
console.log('agent-kit ok');
