'use strict';
const fs = require('node:fs');
const path = require('node:path');
const { URL, fileURLToPath } = require('node:url');
const { errorCode } = require('./comm-common.js');

// ExpoMailComposer's ordered iOS client catalog (58.0.4).
const clients = [
  ['Airmail', 'airmail://'],
  ['Apple Mail', 'message://'],
  ['BlueMail', 'bluemail://'],
  ['Canary', 'canary://'],
  ['Edison Mail', 'edisonmail://'],
  ['Email.cz', 'szn-email://'],
  ['Fastmail', 'fastmail://'],
  ['GMX Mail', 'x-gmxmail-netid-v1://'],
  ['Gmail', 'googlegmail://'],
  ['Mail.ru', 'mailrumail://'],
  ['Outlook', 'ms-outlook://'],
  ['Proton Mail', 'protonmail://'],
  ['Secure Mail', 'ctxmail://'],
  ['Spark', 'readdle-spark://'],
  ['Superhuman', 'superhuman://'],
  ['Telekom Mail', 'telekommail://'],
  ['Tuta Mail', 'tutanota://'],
  ['WEB.DE Mail', 'x-webdemail-netid-v1://'],
  ['Yahoo Mail', 'ymail://'],
  ['Yandex Mail', 'yandexmail://'],
  ['freenet Mail', 'appcenter-f45b4c0b-75c9-2d01-7ab6-41f6a6015be2://'],
  ['myMail', 'mymail-mailto://'],
];

function arrayOfStrings(value, name) {
  if (!Array.isArray(value) || value.some((s) => typeof s !== 'string')) {
    throw Object.assign(new TypeError(name + ' must be an array of strings'), { code: 'ERR_ARGUMENT_CAST' });
  }
  return value;
}
function textBody(html) {
  return html
    .replace(/<br\s*\/?\s*>|<\/p>/gi, '\n')
    .replace(/<[^<>]+>/g, '')
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&nbsp;/g, ' ')
    .replace(/&quot;/g, '"')
    .replace(/&amp;/g, '&');
}
module.exports = function communication(rt, h, { panel, files, coded }) {
  const mail = { available: false, clients: ['message://'] };
  const sms = { available: false };
  const active = new Set();
  const fail = (name, reason) => {
    const method = name.startsWith('SMS') ? 'sendSMSAsync' : 'composeAsync';
    throw coded(errorCode(name), "Calling the '" + method + "' function has failed\n→ Caused by: " + reason);
  };
  const draftField = (label, value) => ({ label, value });
  function getClients() {
    const config = rt.manifest?.extra?.expoClient;
    const plugin = config?.plugins?.some((p) => (Array.isArray(p) ? p[0] : p) === 'expo-mail-composer');
    const schemes = config?.ios?.infoPlist?.LSApplicationQueriesSchemes || [];
    return clients
      .filter(([, url]) => mail.clients.includes(url) && (plugin || schemes.includes(url.split(':')[0])))
      .map(([label, url]) => ({ label, url }));
  }
  function attachment(uri, isMail) {
    let local;
    try {
      local = files.local(uri);
      fs.readFileSync(local);
    } catch {
      if (isMail) {
        let display = uri;
        try {
          display = fileURLToPath(uri);
        } catch {}
        fail('FileSystemReadPermissionException', "File '" + display + "' is not readable");
      }
      try {
        new URL(uri);
      } catch {
        fail('SMSUriException', 'Invalid file uri: ' + uri);
      }
      fail('SMSFileException', 'Failed to attach file: ' + uri);
    }
    return path.basename(local);
  }
  function check(service, available) {
    if (!available) {
      if (service === 'mail')
        fail('CannotSendMailException', "Mail services are not available, make sure you're signed into the Mail app");
      fail('SMSUnavailableException', 'SMS service is not available');
    }
    if (active.has(service)) {
      if (service === 'mail')
        fail(
          'OperationInProgressException',
          'Cannot compose an email because another email composing operation is in progress',
        );
      fail('SMSPendingException', 'SMS sending in progress, await the old request and then try again');
    }
  }
  const addressList = (field, original) =>
    field.value === original.join(', ')
      ? original
      : field.value
          .split(',')
          .map((s) => s.trim())
          .filter(Boolean);
  function called(module, method, args) {
    h.sendEvent('module.called', { module, method, args });
  }
  async function composeAsync(options) {
    if (!options || typeof options !== 'object' || Array.isArray(options))
      throw coded('ERR_ARGUMENT_CAST', 'Expected mail options');
    const recipients = ['recipients', 'ccRecipients', 'bccRecipients'].map((key) =>
      arrayOfStrings(options[key] ?? [], key),
    );
    const body = options.body ?? '';
    if (typeof body !== 'string' || typeof (options.subject ?? '') !== 'string')
      throw coded('ERR_ARGUMENT_CAST', 'Expected string');
    if (options.isHtml != null && typeof options.isHtml !== 'boolean')
      throw coded('ERR_ARGUMENT_CAST', 'Expected boolean isHtml');
    const attachments = arrayOfStrings(options.attachments ?? [], 'attachments');
    check('mail', mail.available);
    const names = attachments.map((uri) => attachment(uri, true));
    const rows = recipients.map((list, i) => draftField(['To', 'Cc', 'Bcc'][i], list.join(', ')));
    const shownBody = options.isHtml ? textBody(body) : body;
    rows.push(draftField('Subject', options.subject ?? ''), draftField('Message', shownBody));
    active.add('mail');
    try {
      for (;;) {
        const choice = await panel('Mail draft', names.join('\n'), ['Send', 'Cancel'], rows, 'Dismiss');
        if (choice === 'Send') {
          if (mail.result === 'failed')
            throw coded('ERR_SENDING_FAILED', 'Something went wrong while trying to send the email: nil');
          const [to, cc, bcc] = rows.slice(0, 3).map((row, i) => addressList(row, recipients[i]));
          const unchangedBody = rows[4].value === shownBody;
          called('ExpoMailComposer', 'composeAsync', [
            {
              ...options,
              recipients: to,
              ccRecipients: cc,
              bccRecipients: bcc,
              subject: rows[3].value,
              body: unchangedBody ? body : rows[4].value,
              isHtml: !!options.isHtml && unchangedBody,
            },
          ]);
          return { status: 'sent' };
        }
        if (choice === 'Dismiss') return { status: 'cancelled' };
        const result = await panel(
          'Close mail draft',
          rows[3].value,
          ['Save Draft', 'Delete Draft', 'Keep Editing'],
          [],
          'Keep Editing',
        );
        if (result !== 'Keep Editing') return { status: result === 'Save Draft' ? 'saved' : 'cancelled' };
      }
    } finally {
      active.delete('mail');
    }
  }
  async function sendSMSAsync(addresses, message, options = {}) {
    arrayOfStrings(addresses, 'addresses');
    if (typeof message !== 'string') throw coded('ERR_ARGUMENT_CAST', 'Expected message string');
    const attachments = options?.attachments ?? [];
    if (!Array.isArray(attachments))
      throw coded('ERR_ARGUMENT_CAST', 'Expected an array of SMS attachments');
    if (attachments.some((a) => !a || ![a.mimeType, a.filename, a.uri].every((v) => typeof v === 'string')))
      throw coded('ERR_ARGUMENT_CAST', 'Invalid SMS attachment');
    check('sms', sms.available);
    active.add('sms');
    try {
      const names = [];
      for (const a of attachments) {
        if (!a.mimeType) fail('SMSMimeTypeException', 'Failed to find UTI for mimeType: ' + a.mimeType);
        if (/^(?:https?:|data:)/i.test(a.uri)) {
          try {
            await h.readUri(a.uri);
          } catch {
            fail('SMSFileException', 'Failed to attach file: ' + a.uri);
          }
        } else attachment(a.uri, false);
        names.push(a.filename);
      }
      const rows = [draftField('To', addresses.join(', ')), draftField('Message', message)];
      const choice = await panel('Text message', names.join('\n'), ['Send', 'Cancel'], rows);
      if (choice !== 'Send') return { result: 'cancelled' };
      if (sms.result === 'failed')
        throw coded(
          'ERR_S_MS_SENDING',
          "User's attempt to save or send an SMS was unsuccessful.\nThis can occur when the device loses connection to WiFi or Cellular",
        );
      called('ExpoSMS', 'sendSMSAsync', [addressList(rows[0], addresses), rows[1].value, options]);
      return { result: 'sent' };
    } finally {
      active.delete('sms');
    }
  }
  return {
    entries: [
      {
        kind: 'expo',
        status: 'simulated',
        name: 'ExpoMailComposer',
        package: 'expo-mail-composer',
        methods: { isAvailableAsync: async () => mail.available, composeAsync, getClients },
      },
      {
        kind: 'expo',
        status: 'simulated',
        name: 'ExpoSMS',
        package: 'expo-sms',
        methods: { isAvailableAsync: async () => sms.available, sendSMSAsync },
      },
    ],
    simulators: {
      mail: (state) => {
        if (typeof state.available === 'boolean') mail.available = state.available;
        if ('result' in state) mail.result = state.result;
        if (Array.isArray(state.clients)) mail.clients = state.clients.map((c) => (typeof c === 'string' ? c : c.url));
      },
      sms: (state) => {
        if (typeof state.available === 'boolean') sms.available = state.available;
        if ('result' in state) sms.result = state.result;
      },
    },
  };
};
