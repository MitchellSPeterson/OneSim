// Both versions of the Expo bridge operate on the same simulated address book.
const { randomUUID } = require('node:crypto');
const fs = require('node:fs');
const uuid = () => randomUUID().toUpperCase();
const local = { id: 'onesim-local', name: 'On My iPhone', type: 'local' };
const seed = {
  contacts: [{ id: 'onesim-robin', givenName: 'Robin', familyName: 'Vale' },
    { id: 'onesim-noor', givenName: 'Noor', familyName: 'Aster' }],
  groups: [], allowed: [],
};
const scalars = ['givenName', 'familyName', 'middleName', 'maidenName', 'nickname', 'prefix', 'suffix',
  'phoneticGivenName', 'phoneticMiddleName', 'phoneticFamilyName', 'company', 'jobTitle', 'department',
  'phoneticCompanyName', 'note', 'image', 'birthday', 'nonGregorianBirthday'];
const lists = { emails: 'Email', phones: 'Phone', dates: 'Date', addresses: 'Address',
  relations: 'Relation', urlAddresses: 'UrlAddress', imAddresses: 'ImAddress', socialProfiles: 'SocialProfile' };
const aliases = { givenName: 'firstName', familyName: 'lastName', prefix: 'namePrefix', suffix: 'nameSuffix',
  phoneticGivenName: 'phoneticFirstName', phoneticMiddleName: 'phoneticMiddleName', phoneticFamilyName: 'phoneticLastName',
  phones: 'phoneNumbers', relations: 'relationships', imAddresses: 'instantMessageAddresses' };
const baseFields = ['firstName', 'lastName', 'middleName', 'nickname', 'maidenName', 'company', 'jobTitle', 'department'];
const fields = [...scalars, ...Object.keys(lists)];
const cap = s => s[0].toUpperCase() + s.slice(1);
const array = value => Array.isArray(value) ? value : [value];
const fullName = c => [c.prefix, c.givenName, c.middleName, c.familyName, c.suffix].filter(Boolean).join(' ') || c.company || null;
const clone = value => JSON.parse(JSON.stringify(value));
const shiftMonth = (d, by) => d && { ...d, month: d.month + by };
function legacyItem(key, item, outward) {
  const out = { ...item };
  const rename = (from, to) => {
    if (!outward) [from, to] = [to, from];
    if (Object.hasOwn(out, from)) { out[to] = out[from]; delete out[from]; }
  };
  if (key === 'emails') rename('address', 'email');
  if (key === 'phones' && outward) out.digits = (out.number || '').replace(/[^0-9+]/g, '');
  if (key === 'addresses') {
    rename('postcode', 'postalCode');
  }
  if (key === 'dates') {
    if (outward) {
      Object.assign(out, shiftMonth(out.date, -1)); delete out.date;
    } else {
      const { year, month, day } = out;
      out.date = shiftMonth({ year, month, day }, 1);
      delete out.year; delete out.month; delete out.day;
    }
  }
  return out;
}
function fromLegacy(input) {
  const out = {};
  for (const key of fields) {
    const val = input[aliases[key] || key];
    if (val == null) continue;
    if (key in lists) out[key] = val.map(v => legacyItem(key, v, false));
    else if (key.endsWith('irthday')) out[key] = shiftMonth(val, 1);
    else out[key] = key === 'image' ? val.uri : val;
  }
  if (input.contactType) out.contactType = input.contactType === 'person' ? 'person' : 'company';
  return out;
}
// Commands accept either bridge's spelling. The email collection has the same
// property name on both bridges, but its address is called 'email' on legacy.
function fromSimulation(input) {
  const converted = { ...fromLegacy(input), ...input };
  if (input.emails) converted.emails = input.emails.map(v => ({ ...v, address: v.address ?? v.email }));
  if (input.image && typeof input.image === 'object') converted.image = input.image.uri;
  return converted;
}
function asLegacy(c, selected, files) {
  const out = { id: c.id, contactType: c.contactType || 'person', imageAvailable: !!c.image };
  if (fullName(c)) out.name = fullName(c);
  for (const key of fields) {
    const alias = aliases[key] || key, val = c[key];
    if (!val || key === 'phoneticCompanyName' || (key === 'note' && !selected)) continue;
    if (selected && !baseFields.includes(alias) && !selected.includes(alias)) continue;
    if (key in lists) {
      if (val.length) out[alias] = val.map(v => legacyItem(key, v, true));
    } else if (key.endsWith('irthday')) out[alias] = shiftMonth(val, -1);
    else out[alias] = key === 'image' ? { uri: val } : val;
  }
  if (c.image && (!selected || selected.includes('rawImage'))) out.rawImage = { uri: c.image };
  for (const key of ['image', 'rawImage']) {
    if (out[key] && selected?.includes(key + 'Base64')) {
      const bytes = fs.readFileSync(files.local(out[key].uri));
      out[key].base64 = 'data:image/' + (bytes[0] === 0xff ? 'jpeg' : 'png') + ';base64,' + bytes.toString('base64');
    }
  }
  return clone(out);
}
function details(c, selected) {
  const out = { id: c.id };
  for (const key of selected ?? ['fullName', 'thumbnail', ...fields]) {
    if (key === 'fullName') out.fullName = fullName(c);
    else if (key === 'note') out.note = null; // Expo Go lacks the restricted notes entitlement.
    else if (key === 'thumbnail') out.thumbnail = c.image || null;
    else if (fields.includes(key)) out[key] = c[key] || (Object.hasOwn(lists, key) ? [] : null);
  }
  return clone(out);
}
const collator = new Intl.Collator('en', { sensitivity: 'base' });
function ordered(rows, sort) {
  if (!sort || sort === 'none') return rows;
  const family = ['lastName', 'familyName', 'userDefault'].includes(sort);
  const key = family ? 'familyName' : 'givenName', secondary = family ? 'givenName' : 'familyName';
  return [...rows].sort((a, b) => collator.compare(a[key] || a[secondary] || '', b[key] || b[secondary] || '') ||
    collator.compare(a[secondary] || '', b[secondary] || ''));
}
const fold = s => (s || '').normalize('NFD').replace(/\p{M}/gu, '').toLocaleLowerCase();
const matches = (c, name) => [fullName(c), c.nickname, c.company,
  [c.phoneticGivenName, c.phoneticMiddleName, c.phoneticFamilyName].filter(Boolean).join(' ')].some(v => fold(v).includes(fold(name)));

module.exports = function contacts(rt, h, ctx) {
  const { emitOn, files, panel, coded } = ctx;
  const book = ctx.store('contacts.json', seed);
  const permissions = {
    getPermissionsAsync: async () => ctx.permission('contacts'),
    requestPermissionsAsync: async () => ctx.requestPermission('contacts'),
  };
  function read(code = 'ERR_CONTACT_SERIALIZATION') {
    const permission = ctx.permission('contacts');
    if (!permission.granted) throw coded(code, 'Access to contacts was denied.');
    return book.read();
  }
  const limited = () => ctx.permission('contacts').accessPrivileges === 'limited';
  function visible(db) {
    if (!limited()) return db.contacts;
    const allowed = new Set(db.allowed);
    return db.contacts.filter(c => allowed.has(c.id));
  }
  function save(db) {
    book.write(db);
    emitOn('ExpoContacts', 'onContactsChange', { body: null });
    emitOn('ExpoContactsNext', 'contactsDidChange', { body: null });
  }
  function record(db, id, error = 'ERR_CONTACT_NOT_FOUND') {
    const c = visible(db).find(x => x.id === id);
    if (!c) throw coded(error, error === 'ERR_FAILED_TO_GET_MUTABLE_CONTACT' ? 'Could not get a mutable contact from the contact' :
      error === 'ERR_FAILED_TO_GET_CONTACT' ? 'Failed to get contact with id: ' + id : 'Failed to find a contact with id: ' + id);
    return c;
  }
  function group(db, id, legacy = false) {
    const g = db.groups.find(x => x.id === id);
    if (!g) throw legacy ? coded('ERR_FAILED_TO_GET_GROUP', 'Failed to get group with id: ' + id)
      : coded('ERR_GROUP_NOT_FOUND', 'Failed to find a group with id: ' + id);
    return g;
  }
  function checkContainer(id) {
    if (id != null && id !== local.id) throw coded('ERR_FAILED_TO_SAVE', 'Failed to provide a contact identifier');
  }
  function imageUri(uri) {
    if (!uri.startsWith('file:')) throw coded('ERR_REMOTE_IMAGE_URI', 'Expected a local image URI');
    try {
      const source = files.local(uri);
      const dest = files.legacyConstants.cacheDirectory + 'Contacts/';
      fs.mkdirSync(files.local(dest, true), { recursive: true });
      const extension = /\.(png|jpe?g|webp|gif|heic|tiff?)$/i.exec(source)?.[0] || '';
      const target = dest + uuid() + extension;
      fs.copyFileSync(source, files.local(target, true));
      return target;
    } catch { throw coded('ERR_FAILED_TO_OPEN_IMAGE', 'Could not open provided image'); }
  }
  const itemFields = {
    emails: ['address'], phones: ['number'], dates: ['date'], addresses: ['street', 'city', 'region', 'postcode', 'country'],
    relations: ['name'], urlAddresses: ['url'], imAddresses: ['username', 'service'],
    socialProfiles: ['username', 'service', 'url', 'userId'],
  };
  function listItem(key, value, id = uuid()) {
    const item = { id, label: value.label?.trim() || 'other' };
    for (const field of itemFields[key]) {
      item[field] = field === 'date' ? clone(value.date ?? {}) : value[field] ?? '';
    }
    return item;
  }
  function apply(c, input, patch = false) {
    for (const key of [...fields, 'contactType']) {
      if (input[key] === undefined) continue;
      const val = input[key];
      if (Object.hasOwn(lists, key)) {
        const items = val ?? [];
        if (!patch) c[key] = items.map(v => listItem(key, v));
        else {
          const updates = new Map(items.filter(v => v.id != null).map(v => [v.id, v]));
          c[key] = (c[key] || []).filter(v => updates.has(v.id)).map(v => listItem(key, { ...v, ...updates.get(v.id) }, v.id))
            .concat(items.filter(v => v.id == null).map(v => listItem(key, v)));
        }
      } else c[key] = key === 'image' && val ? imageUri(val) : clone(val);
    }
  }
  function add(db, input, id = uuid(), allow = true) {
    const c = { id };
    apply(c, input);
    db.contacts.push(c);
    if (allow && limited()) db.allowed.push(id);
    return id;
  }
  function remove(db, id) {
    db.contacts = db.contacts.filter(c => c.id !== id);
    db.allowed = db.allowed.filter(v => v !== id);
    for (const g of db.groups) g.members = g.members.filter(v => v !== id);
  }
  function nextRows(q, filter = () => true) {
    const rows = visible(read()).filter(c => filter(c) && (!q?.name || matches(c, q.name)));
    const offset = Math.max(0, q?.offset || 0);
    // ContactRepository tests its limit immediately after appending the contact.
    return ordered(rows, q?.sortOrder ?? 'userDefault').slice(offset, q?.limit == null ? undefined : offset + Math.max(1, q.limit));
  }
  function legacyPage(q = {}) {
    const db = read();
    if (q.fields?.includes('note')) throw coded('ERR_CONTACT_SERIALIZATION', 'The app lacks the contacts notes entitlement');
    let rows = visible(db);
    if (q.id != null) { const ids = new Set(array(q.id)); rows = rows.filter(c => ids.has(c.id)); }
    else if (q.name != null) rows = rows.filter(c => matches(c, q.name));
    else if (q.groupId != null) {
      const members = new Set(db.groups.find(g => g.id === q.groupId)?.members);
      rows = rows.filter(c => members.has(c.id));
    } else if (q.containerId != null) rows = rows.filter(c => c.id === q.containerId); // SDK 58 constructs an identifier predicate here.
    const total = rows.length, offset = q.pageOffset ?? 0, size = q.pageSize ?? 0;
    rows = ordered(rows, q.sort);
    return { data: size > 0 ? rows.slice(Math.max(0, offset), Math.max(0, offset + size)) : rows,
      total, hasNextPage: size > 0 && offset + size < total, hasPreviousPage: offset > 0 };
  }
  const handleIds = new WeakMap();
  class Handle extends h.expo.SharedObject {
    constructor(id) {
      super();
      if (typeof id !== 'string') throw new TypeError('Expected a string identifier');
      handleIds.set(this, id);
    }
    get id() {
      if (!handleIds.has(this)) throw coded('ERR_SHARED_OBJECT_NOT_FOUND', 'The contact store object has been released');
      return handleIds.get(this);
    }
    release() {
      handleIds.delete(this);
      super.release?.();
    }
  }
  class Contact extends Handle {
    static async getAll(q) { return nextRows(q).map(c => new Contact(c.id)); }
    static async getAllDetails(fields, q) { return nextRows(q).map(c => details(c, fields)); }
    static async getCount() { return visible(read()).length; }
    static async hasAnyContacts() { return visible(read()).length > 0; }
    static async create(data) { const db = read(); const id = add(db, data); save(db); return new Contact(id); }
    async getDetails(fields) { return details(record(read(), this.id), fields); }
    async patch(data) { mutate(this.id, data, 'patch'); }
    async update(data) { mutate(this.id, data, 'replace'); }
    async delete() { const db = read(); record(db, this.id, 'ERR_FAILED_TO_GET_MUTABLE_CONTACT'); remove(db, this.id); save(db); return true; }
    static async presentPicker() { const c = await picker(); return c && new Contact(c.id); }
    static async presentCreateForm(data, options) { return form(null, data, options); }
    static async presentAccessPicker() { return (await accessPicker()).map(id => new Contact(id)); }
    async editWithForm(options) { await form(this.id, null, options); }
  }
  function mutate(id, data, mode) {
    const db = read();
    const c = record(db, id, 'ERR_FAILED_TO_GET_MUTABLE_CONTACT');
    if (mode === 'patch' && data.note !== undefined) throw coded('ERR_CONTACT_NOTES_NOT_ACCESSIBLE', 'The app lacks the contacts notes entitlement');
    if (mode === 'replace') {
      data = { ...data };
      for (const key of fields) {
        if (['birthday', 'nonGregorianBirthday', 'note'].includes(key)) delete data[key];
        else delete c[key];
      }
    }
    apply(c, data, mode === 'patch'); save(db);
  }
  for (const key of [...scalars, 'fullName', 'thumbnail']) {
    Contact.prototype['get' + cap(key)] = async function () {
      if (key === 'note') throw coded('ERR_CONTACT_NOTES_NOT_ACCESSIBLE', 'The app lacks the contacts notes entitlement');
      return details(record(read(), this.id, 'ERR_FAILED_TO_GET_MUTABLE_CONTACT'), [key])[key];
    };
    if (scalars.includes(key)) Contact.prototype['set' + cap(key)] = async function (value) {
      if (key === 'note') throw coded('ERR_CONTACT_NOTES_NOT_ACCESSIBLE', 'The app lacks the contacts notes entitlement');
      mutate(this.id, { [key]: value }, 'patch');
    };
  }
  for (const [key, singular] of Object.entries(lists)) {
    Contact.prototype['get' + cap(key)] = async function () { return clone(record(read(), this.id)[key] || []); };
    for (const action of ['add', 'update', 'delete']) {
      Contact.prototype[action + singular] = async function (value) {
        const db = read(), c = record(db, this.id, 'ERR_FAILED_TO_GET_MUTABLE_CONTACT');
        const items = c[key] ||= [];
        if (action === 'add') {
          const item = listItem(key, value); items.push(item); save(db); return item.id;
        }
        const index = items.findIndex(v => v.id === value.id);
        if (index < 0) throw coded('ERR_FAILED_TO_GET_CONTACT_PROPERTY', 'Could not get a property from the contact for id: ' + value.id);
        if (action === 'delete') items.splice(index, 1);
        else items[index] = listItem(key, value, value.id);
        save(db); return true;
      };
    }
  }
  function member(groupId, contactId, adding, legacy = false) {
    const db = read();
    record(db, contactId, legacy ? 'ERR_FAILED_TO_GET_CONTACT' : 'ERR_CONTACT_NOT_FOUND');
    const g = group(db, groupId, legacy);
    if (adding && !g.members.includes(contactId)) g.members.push(contactId);
    if (!adding) g.members = g.members.filter(id => id !== contactId);
    save(db);
  }
  class Group extends Handle {
    static async create(name, containerId) {
      const db = read(); checkContainer(containerId);
      const id = uuid(); db.groups.push({ name, id, members: [] }); save(db); return new Group(id);
    }
    static async getAll(containerId) {
      const db = read(); return !containerId || containerId === local.id ? db.groups.map(g => new Group(g.id)) : [];
    }
    async getName() { return read().groups.find(g => g.id === this.id)?.name ?? null; }
    async setName(name) { const db = read(); group(db, this.id).name = name; save(db); }
    async addContact(c) { member(this.id, c.id, true); }
    async removeContact(c) { member(this.id, c.id, false); }
    async getContacts(q) {
      const ids = new Set(read().groups.find(g => g.id === this.id)?.members);
      return nextRows(q, c => ids.has(c.id)).map(c => new Contact(c.id));
    }
    async delete() { const db = read(); group(db, this.id); db.groups = db.groups.filter(g => g.id !== this.id); save(db); }
  }
  class Container extends Handle {
    static async getDefault() { read(); return new Container(local.id); }
    static async getAll() { return [await Container.getDefault()]; }
    async getName() { read(); return this.id === local.id ? local.name : null; }
    async getType() { read(); return this.id === local.id ? local.type : 'unknown'; }
    async getGroups() { return Group.getAll(this.id); }
    async getContacts(q) { return nextRows(q, () => this.id === local.id).map(c => new Contact(c.id)); }
  }
  let picking = false, granting = false, currentForm;
  function labels(rows, reserved) {
    const options = new Map(), used = new Set(reserved);
    for (const row of rows) {
      const name = fullName(row) || 'Unnamed contact';
      let label = name;
      if (used.has(label)) label += ' (' + row.id + ')';
      while (used.has(label)) label += ' ';
      options.set(label, row); used.add(label);
    }
    return options;
  }
  async function picker() {
    if (picking) throw coded('ERR_CONTACT_PICKING_IN_PROGRESS', 'Different contact picking in progress. Await other contact picking first');
    picking = true;
    try {
      const options = labels(book.read().contacts, ['Cancel']);
      const choice = await panel('Contacts', 'Choose a contact', [...options.keys(), 'Cancel']);
      return options.get(choice) || null;
    } finally { picking = false; }
  }
  async function accessPicker() {
    if (granting) throw coded('ERR_ACCESS_PICKER_ALREADY_PRESENTED', 'Contact access picker is already presented');
    granting = true;
    try {
      if (!limited()) return [];
      const db = read(), selected = new Set(), allowed = new Set(db.allowed);
      const options = labels(db.contacts.filter(c => !allowed.has(c.id)), ['Done', 'Cancel']);
      while (true) {
        const choice = await panel('Share Contacts', 'Select contacts to share', [...options.keys(), 'Done', 'Cancel']);
        if (choice === 'Done') break;
        if (!options.has(choice)) return [];
        selected.add(options.get(choice).id); options.delete(choice);
      }
      if (!limited() || !selected.size) return [];
      const latest = read();
      const ids = latest.contacts.filter(c => selected.has(c.id) && !latest.allowed.includes(c.id)).map(c => c.id);
      latest.allowed = [...latest.allowed, ...ids]; save(latest); return ids;
    } finally { granting = false; }
  }
  async function form(id, data, options = {}) {
    if (currentForm) throw coded('ERR_CONTACT_MANIPULATION_IN_PROGRESS', 'Different contact manipulation in progress. Await other contact manipulation first');
    const c = id == null ? data : record(read(), id);
    if (!c) throw coded('ERR_FAILED_TO_CREATE_VIEW_CONTROLLER', 'Could not build controller, invalid props');
    const cancel = options?.cancelButtonTitle || 'Cancel';
    const done = id == null ? 'Save' : 'Done';
    const editableKeys = { givenName: 'First name', familyName: 'Last name', company: 'Company' };
    const keys = options?.allowsEditing === false ? [] : Object.keys(editableKeys).filter(key =>
      !options?.displayedPropertyKeys || [key, aliases[key]].some(k => options.displayedPropertyKeys.includes(k)));
    const rows = keys.map(key => ({ label: editableKeys[key], value: c[key] || '' }));
    const presentation = panel(id == null ? 'New Contact' : 'Contact', options?.message || fullName(c) || '',
      options?.showsCancelButton === false ? [done] : [done, cancel], rows, cancel);
    const sheet = rt.alerts?.at(-1);
    let dismiss;
    const dismissed = new Promise(resolve => { dismiss = () => resolve(null); });
    currentForm = () => {
      const index = rt.alerts?.indexOf(sheet) ?? -1;
      if (index >= 0) {
        rt.alerts.splice(index, 1);
        sheet.run.get(sheet.layer.dismiss)?.();
        rt.scheduleEmit();
      }
      dismiss();
    };
    try {
      if (await Promise.race([presentation, dismissed]) !== done) return false;
      const edits = {};
      keys.forEach((key, i) => { if (rows[i].value !== (c[key] || '')) edits[key] = rows[i].value; });
      if (id == null) {
        const db = read(), g = options?.groupId && group(db, options.groupId);
        const added = add(db, { ...data, ...edits }); if (g) g.members.push(added); save(db);
      } else if (Object.keys(edits).length) mutate(id, edits, 'patch');
      return true;
    } finally { currentForm = null; }
  }
  const escapeVCard = v => String(v ?? '').replace(/\\/g, '\\\\').replace(/\r\n|\n|\r/g, '\\n').replace(/[,;]/g, '\\$&');
  function vcard(c) {
    const lines = ['BEGIN:VCARD', 'VERSION:3.0', 'N:' + [c.familyName, c.givenName, c.middleName, c.prefix, c.suffix].map(escapeVCard).join(';'),
      'FN:' + escapeVCard(fullName(c))];
    const put = (key, value) => { if (value) lines.push(key + ':' + escapeVCard(value)); };
    if (c.company || c.department) lines.push('ORG:' + [c.company, c.department].map(escapeVCard).join(';'));
    put('TITLE', c.jobTitle); put('NICKNAME', c.nickname);
    if (c.birthday) {
      const { year, month, day } = c.birthday;
      const date = String(month).padStart(2, '0') + '-' + String(day).padStart(2, '0');
      lines.push((year == null ? 'BDAY;X-APPLE-OMIT-YEAR=1604:1604-' : 'BDAY:' + year + '-') + date);
    }
    for (const email of c.emails || []) put('EMAIL', email.address);
    for (const phone of c.phones || []) put('TEL', phone.number);
    for (const url of c.urlAddresses || []) put('URL', url.url);
    for (const a of c.addresses || []) lines.push('ADR:' + ['', '', a.street, a.city, a.region, a.postcode, a.country].map(escapeVCard).join(';'));
    // Fold at 75 UTF-8 octets, without splitting a multibyte character.
    const folded = [];
    for (const line of lines) {
      let chunk = '', length = 0;
      for (const ch of line) {
        const bytes = Buffer.byteLength(ch);
        if (length + bytes > 75) { folded.push(chunk); chunk = ' '; length = 1; }
        chunk += ch; length += bytes;
      }
      folded.push(chunk);
    }
    return folded.concat('END:VCARD', '').join('\r\n');
  }
  const legacy = {
    ...permissions, hasContactsAsync: async () => visible(read('ERR_CONTACTS_CHECK_FAILED')).length > 0,
    getContactsAsync: async q => {
      const page = legacyPage(q); return { ...page, data: page.data.map(c => asLegacy(c, q?.fields, files)) };
    },
    addContactAsync: async (input, container) => {
      checkContainer(container); const db = read(); const id = add(db, fromLegacy(input)); save(db); return id;
    },
    updateContactAsync: async input => {
      const db = read(); apply(record(db, input.id, 'ERR_FAILED_TO_GET_CONTACT'), fromLegacy(input)); save(db); return input.id;
    },
    removeContactAsync: async id => {
      const db = read(); record(db, id, 'ERR_FAILED_TO_GET_CONTACT'); remove(db, id); save(db);
    },
    writeContactToFileAsync: async q => {
      const rows = legacyPage(q).data;
      const dir = files.legacyConstants.cacheDirectory + 'Contacts/';
      await files.legacy.makeDirectoryAsync(dir, { intermediates: true });
      const name = rows.length === 1 && fullName(rows[0]);
      // Keep path components and filesystem filename limits independent of guest input.
      const basename = name && Buffer.byteLength(name) < 245 ? name.replace(/[\s/\\\x00-\x1f]/g, '_') : uuid();
      const uri = dir + encodeURIComponent(Buffer.from(basename).toString('utf8')) + '.vcf';
      await files.legacy.writeAsStringAsync(uri, rows.map(vcard).join('')); return uri;
    },
    getDefaultContainerIdentifierAsync: async () => (await Container.getDefault()).id,
    getContainersAsync: async (q = {}) => {
      const db = read();
      const include = q.contactId != null ? visible(db).some(c => c.id === q.contactId)
        : q.groupId != null ? db.groups.some(g => g.id === q.groupId)
        : q.containerId == null || array(q.containerId).includes(local.id);
      return include ? [{ ...local }] : [];
    },
    getGroupsAsync: async (q = {}) => read().groups.filter(g => q.groupName != null ? g.name === q.groupName
      : q.containerId != null ? q.containerId === local.id : q.groupId == null || g.id === q.groupId).map(({ id, name }) => ({ id, name })),
    createGroupAsync: async (name, container) => (await Group.create(name, container)).id,
    updateGroupNameAsync: async (name, id) => {
      const db = read(); group(db, id, true).name = name; save(db);
    },
    removeGroupAsync: async id => {
      const db = read(); group(db, id, true); db.groups = db.groups.filter(g => g.id !== id); save(db);
    },
    addExistingGroupToContainerAsync: async (id, container) => {
      checkContainer(container); const g = group(read(), id, true); return { id, name: g.name };
    },
    addExistingContactToGroupAsync: async (id, g) => member(g, id, true, true),
    removeContactFromGroupAsync: async (id, g) => member(g, id, false, true),
    presentFormAsync: async (id, data, options) => { await form(id, data && fromLegacy(data), options); },
    dismissFormAsync: async () => { if (!currentForm) return false; currentForm(); return true; },
    presentContactPickerAsync: async () => { const c = await picker(); return c ? asLegacy(c) : undefined; },
    presentAccessPickerAsync: accessPicker,
  };
  const entry = { package: 'expo-contacts', kind: 'expo', status: 'implemented', permissions: ['contacts'] };
  return {
    entries: [
      { ...entry, name: 'ExpoContacts', events: ['onContactsChange'], methods: legacy },
      { ...entry, name: 'ExpoContactsNext', events: ['contactsDidChange'], constants: { Contact, Group, Container }, methods: permissions },
    ],
    simulators: {
      contacts(state, replay) {
        if (replay) return;
        const db = state.reset ? clone(seed) : book.read();
        if (state.allowed) db.allowed = [...new Set(state.allowed)];
        const knownIds = new Set(db.contacts.map(c => c.id));
        for (const input of array(state.add ?? [])) {
          const id = input.id ?? uuid();
          if (knownIds.has(id)) continue;
          knownIds.add(id);
          add(db, fromSimulation(input), id, false);
        }
        for (const input of array(state.update ?? [])) {
          const c = db.contacts.find(c => c.id === input.id);
          if (c) apply(c, fromSimulation(input));
        }
        for (const id of array(state.remove ?? [])) remove(db, id?.id ?? id);
        save(db);
      },
    },
  };
};
