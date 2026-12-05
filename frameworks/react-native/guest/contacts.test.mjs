import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import contacts from './contacts.js';
import filesystem from './filesystem.js';
import common from './comm-common.js';

function harness(t) {
  const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'onesim-contacts-'));
  t.after(() => fs.rmSync(dataDir, { recursive: true, force: true }));
  const h = { cfg: { dataDir }, expo: { SharedObject: class {} } };
  const files = filesystem(h);
  function load() {
    const rt = { alerts: [], scheduleEmit() {} };
    const events = [];
    let seq = 0;
    const ctx = common.createContext(rt, h, files, (...args) => events.push(args), () => ++seq,
      (code, message) => Object.assign(Error(message), { code }));
    const { entries, simulators } = contacts(rt, h, ctx);
    const api = Object.assign({}, ...entries.map(e => e.constants));
    function tap(label) {
      const sheet = rt.alerts.pop();
      assert.ok(sheet);
      const button = sheet.layer.content.child.children.find(c => c.kind === 'button' && c.label.text === label);
      assert.ok(button, 'Missing button ' + label);
      sheet.run.get(button.action)();
    }
    return { ...api, legacy: entries[0].methods, ctx, rt, events, simulate: simulators.contacts, tap };
  }
  return { ...load(), load };
}

test('permission outcomes, limited visibility, two change events and persistent shared state', async t => {
  const a = harness(t);
  assert.equal((await a.legacy.getPermissionsAsync()).status, 'undetermined');
  await assert.rejects(a.legacy.hasContactsAsync(), { code: 'ERR_CONTACTS_CHECK_FAILED' });
  const permission = a.legacy.requestPermissionsAsync();
  a.tap('Continue');
  await Promise.resolve();
  a.tap('Allow Limited Access');
  assert.equal((await permission).accessPrivileges, 'limited');
  assert.equal(await a.Contact.getCount(), 0);
  const c = await a.Contact.create({ givenName: 'زهرة', familyName: '👨‍👩‍👧' });
  assert.equal(await c.getFullName(), 'زهرة 👨‍👩‍👧');
  assert.equal((await a.legacy.getContactsAsync()).total, 1);
  const b = a.load();
  assert.deepEqual(await new b.Contact(c.id).getDetails([]), { id: c.id });
  await assert.rejects(new b.Contact('onesim-robin').getDetails(), { code: 'ERR_CONTACT_NOT_FOUND' });
  assert.deepEqual(a.events.map(e => e[1]), ['onContactsChange', 'contactsDidChange']);
  const selection = b.Contact.presentAccessPicker(); b.tap('Robin Vale'); await Promise.resolve(); b.tap('Done');
  assert.deepEqual((await selection).map(c => c.id), ['onesim-robin']);
  assert.equal(await a.Contact.getCount(), 2);
  b.ctx.setPermission('contacts', 'denied');
  await assert.rejects(new b.Contact(c.id).getDetails());
  b.simulate({ reset: true }, true);
  assert.equal(await a.Contact.getCount(), 2);
});

test('legacy and next paging preserve different zero/negative semantics across 5000 Unicode records', async t => {
  const a = harness(t);
  a.ctx.setPermission('contacts', 'granted');
  a.simulate({ add: Array.from({ length: 5000 }, (_, i) => ({ id: 'row-' + i, givenName: 'Zoë' + i })) });
  const page = await a.legacy.getContactsAsync({ name: 'ZOE', pageOffset: 4995, pageSize: 4 });
  assert.equal(page.total, 5000);
  assert.deepEqual([page.data[0].id, page.data.length, page.hasNextPage, page.hasPreviousPage], ['row-4995', 4, true, true]);
  for (const size of [0, -9]) {
    assert.equal((await a.legacy.getContactsAsync({ name: 'Zoë', pageOffset: 4999, pageSize: size })).data.length, 5000);
    assert.equal((await a.Contact.getAll({ limit: size, offset: -1 })).length, 1);
  }
  assert.deepEqual(await a.Contact.getAllDetails([], { offset: Number.MAX_SAFE_INTEGER }), []);
  assert.equal((await a.legacy.getContactsAsync({ pageSize: 2, pageOffset: -1 })).data.length, 1);
  assert.deepEqual((await a.legacy.getContactsAsync({ id: [] })).data, []);
});

test('contact fields, nested list identity, groups and container queries interoperate across APIs', async t => {
  const a = harness(t); a.ctx.setPermission('contacts', 'granted');
  const container = await a.Container.getDefault();
  const id = await a.legacy.addContactAsync({ firstName: 'Ana', emails: [{ email: 'a@example.invalid' }],
    birthday: { month: 0, day: 2 }, contactType: 'person' }, container.id);
  const contact = new a.Contact(id), g = await a.Group.create('家庭', container.id);
  await a.legacy.addExistingContactToGroupAsync(id, g.id);
  const email = (await contact.getEmails())[0];
  assert.equal(email.address, 'a@example.invalid');
  assert.deepEqual(await contact.getBirthday(), { month: 1, day: 2 });
  const item = await contact.addEmail({ address: 'b@example.invalid' });
  await contact.patch({ emails: [{ id: item, label: 'work' }], familyName: 'Ortiz' });
  assert.deepEqual(await contact.getEmails(), [{ address: 'b@example.invalid', label: 'work', id: item }]);
  assert.equal(await contact.updateEmail({ id: item, address: 'c@example.invalid' }), true);
  await assert.rejects(contact.deleteEmail({ id: 'missing' }), { code: 'ERR_FAILED_TO_GET_CONTACT_PROPERTY' });
  assert.equal(await contact.deleteEmail({ id: item }), true);
  await contact.update({ nickname: 'Sol' });
  assert.equal(await contact.getFamilyName(), null);
  assert.equal((await contact.getBirthday()).month, 1);
  assert.deepEqual((await g.getContacts({ name: 'Sol' })).map(c => c.id), [id]);
  assert.deepEqual(await a.legacy.getGroupsAsync({ groupName: '家庭' }), [{ id: g.id, name: '家庭' }]);
  assert.equal((await container.getContacts()).length, 3);
  assert.deepEqual((await container.getGroups()).map(g => g.id), [g.id]);
  assert.deepEqual(await a.legacy.getContainersAsync({ groupId: 'other' }), []);
  assert.equal(await new a.Group('other').getName(), null);
  assert.equal(await new a.Container('other').getType(), 'unknown');
  assert.deepEqual((await a.legacy.getContactsAsync({ containerId: container.id })).data, []);
  await assert.rejects(a.Group.create('invalid', 'other'), { code: 'ERR_FAILED_TO_SAVE' });
  await contact.delete(); assert.equal((await g.getContacts()).length, 0);
  await assert.rejects(a.legacy.updateContactAsync({ id }), { code: 'ERR_FAILED_TO_GET_CONTACT' });
  await assert.rejects(contact.getGivenName(), { code: 'ERR_FAILED_TO_GET_MUTABLE_CONTACT' });
  await assert.rejects(contact.getDetails(), { code: 'ERR_CONTACT_NOT_FOUND' });
  await g.delete();
  await assert.rejects(g.setName('missing'), { code: 'ERR_GROUP_NOT_FOUND' });
});

test('picker cancellation, editable form, concurrent presentation and vCard escaping', async t => {
  const a = harness(t);
  const picker = a.Contact.presentPicker();
  await assert.rejects(a.Contact.presentPicker(), { code: 'ERR_CONTACT_PICKING_IN_PROGRESS' });
  a.tap('Cancel'); assert.equal(await picker, null);
  a.ctx.setPermission('contacts', 'granted');
  const pending = a.Contact.presentCreateForm({ givenName: 'A' });
  await assert.rejects(a.Contact.presentCreateForm({}), { code: 'ERR_CONTACT_MANIPULATION_IN_PROGRESS' });
  const input = a.rt.alerts[0].layer.content.child.children.find(row => row.kind === 'text_field');
  assert.ok(a.ctx.input(input.field, 'A/B,C;D\nE'));
  a.tap('Save'); assert.equal(await pending, true);
  const c = (await a.Contact.getAll({ name: 'A/B' }))[0];
  const uri = await a.legacy.writeContactToFileAsync({ id: c.id });
  assert.match(uri, /\/Caches\/Contacts\/[^/]+\.vcf$/);
  assert.ok(fs.readFileSync(new URL(uri), 'utf8').includes('FN:A/B\\,C\\;D\\nE\r\n'));
  const form = a.legacy.presentFormAsync(c.id, null, {});
  assert.equal(await a.legacy.dismissFormAsync(), true);
  await form;
  assert.equal(await a.legacy.dismissFormAsync(), false);
  assert.equal(a.rt.alerts.length, 0);
});

test('each native list mutator preserves its identifier, each scalar setter accepts clearing', async t => {
  const a = harness(t); a.ctx.setPermission('contacts', 'granted');
  const c = await a.Contact.create({});
  const cases = [
    ['Email', 'Emails', { address: 'one@example.invalid' }], ['Phone', 'Phones', { number: '+1 (555) 0101' }],
    ['Date', 'Dates', { date: { month: 12, day: 31 } }], ['Address', 'Addresses', { city: '東京' }],
    ['Relation', 'Relations', { name: 'A' }], ['UrlAddress', 'UrlAddresses', { url: 'https://example.invalid' }],
    ['ImAddress', 'ImAddresses', { username: 'أ' }], ['SocialProfile', 'SocialProfiles', { userId: 'a' }],
  ];
  for (const [single, plural, value] of cases) {
    const id = await c['add' + single](value);
    assert.equal(await c['update' + single]({ ...value, id, label: 'work' }), true);
    const [row] = await c['get' + plural]();
    assert.equal(row.id, id); assert.equal(row.label, 'work');
    assert.equal(await c['delete' + single]({ id }), true);
    assert.deepEqual(await c['get' + plural](), []);
  }
  for (const key of ['GivenName', 'FamilyName', 'MiddleName', 'Nickname', 'MaidenName', 'Prefix', 'Suffix',
    'PhoneticGivenName', 'PhoneticFamilyName', 'PhoneticMiddleName', 'PhoneticCompanyName', 'Company', 'JobTitle', 'Department']) {
    await c['set' + key]('𠮷');
    assert.equal(await c['get' + key](), '𠮷');
    await c['set' + key](null);
    assert.equal(await c['get' + key](), null);
  }
  await assert.rejects(c.setNote('value'), { code: 'ERR_CONTACT_NOTES_NOT_ACCESSIBLE' });
  const originalId = c.id;
  c.release();
  await assert.rejects(c.getDetails(), { code: 'ERR_SHARED_OBJECT_NOT_FOUND' });
  assert.equal((await new a.Contact(originalId).getDetails()).id, originalId);
});

test('contact image survives removal of its source file, export respects requested fields', async t => {
  const a = harness(t); a.ctx.setPermission('contacts', 'granted');
  const source = a.ctx.files.legacyConstants.documentDirectory + 'portrait.png';
  const encoded = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMBAAZ/30kAAAAASUVORK5CYII=';
  fs.writeFileSync(new URL(source), Buffer.from(encoded, 'base64'));
  const c = await a.Contact.create({ image: source });
  fs.unlinkSync(new URL(source));
  assert.ok(fs.existsSync(new URL(await c.getImage())));
  const { data: [row] } = await a.legacy.getContactsAsync({ id: c.id, fields: ['rawImage', 'rawImageBase64'] });
  assert.equal(row.image, undefined); assert.equal(row.rawImage.base64, 'data:image/png;base64,' + encoded);
  await assert.rejects(c.setImage('https://example.invalid/photo.png'), { code: 'ERR_REMOTE_IMAGE_URI' });
  await assert.rejects(c.setImage(source), { code: 'ERR_FAILED_TO_OPEN_IMAGE' });
  await c.setImage(null); assert.equal(await c.getThumbnail(), null);
});
