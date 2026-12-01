'use strict';
const fs = require('node:fs');
const path = require('node:path');

// Same exception class to code conversion as expo-modules-core's CodedError.swift.
function errorCode(name) {
  return (
    'ERR_' +
    name
      .replace(/(Error|Exception)?(<.*>)?$/, '')
      .replace(/(.)([A-Z])/g, '$1_$2')
      .toUpperCase()
  );
}

function createContext(rt, h, files, emitOn, nextId, coded) {
  const store = (filename, seed) => {
    const file = path.join(h.cfg.dataDir, filename);
    return {
      read() {
        try {
          return JSON.parse(fs.readFileSync(file, 'utf8'));
        } catch (e) {
          if (e.code !== 'ENOENT') throw e;
          return JSON.parse(JSON.stringify(typeof seed === 'function' ? seed() : seed));
        }
      },
      write(value) {
        fs.writeFileSync(file + '.tmp', JSON.stringify(value));
        fs.renameSync(file + '.tmp', file);
      },
    };
  };
  const access = store('communication-permissions.json', {});
  const perms = access.read();
  const pending = new Map();
  const fields = new Map();
  function input(id, value) {
    const field = fields.get(id);
    if (!field) return false;
    field.text = value;
    rt.scheduleEmit();
    return true;
  }
  // A guest-owned sheet. Optional editable rows are updated by text_input on the normal wire.
  function panel(title, message, choices, rows = [], dismissChoice = 'Cancel') {
    return new Promise((resolve) => {
      const run = new Map();
      const prefix = 'communication-' + nextId();
      const text = (id, value, style) => ({
        kind: 'text',
        id: prefix + id,
        text: value,
        ...(style && { modifiers: [{ font: { style } }] }),
      });
      const children = [text('-title', title, 'title2')];
      if (message) children.push(text('-detail', message));
      const editable = rows.map((row, index) => {
        const field = {
          kind: 'text_field',
          id: prefix + '-field' + index,
          field: nextId(),
          placeholder: row.label,
          text: row.value,
          input_style: 'rounded_border',
        };
        fields.set(field.field, field);
        children.push(text('-label' + index, row.label, 'caption'), field);
        return field;
      });
      const finish = (selected) => {
        editable.forEach((field, index) => {
          rows[index].value = field.text;
          fields.delete(field.field);
        });
        resolve(selected);
      };
      for (const [index, choice] of choices.entries()) {
        const action = nextId();
        run.set(action, () => finish(choice));
        children.push({
          kind: 'button',
          id: prefix + '-action' + index,
          action,
          label: text('-button' + index, choice),
        });
      }
      const dismiss = nextId();
      run.set(dismiss, () => finish(dismissChoice));
      const stack = {
        kind: 'vstack',
        id: prefix + '-stack',
        spacing: 14,
        alignment: 'leading',
        children,
        modifiers: [{ padding: { top: 22, leading: 24, bottom: 24, trailing: 24 } }],
      };
      rt.alerts.push({
        kind: 'sheet',
        run,
        layer: {
          kind: 'sheet',
          dismiss,
          dragIndicator: true,
          content: { kind: 'scroll', id: prefix + '-scroll', axis: 'vertical', child: stack },
        },
      });
      rt.scheduleEmit();
    });
  }
  const usageKeys = {
    calendar: ['NSCalendarsFullAccessUsageDescription', 'calendarPermission', 'access your calendars'],
    calendarWriteOnly: [
      'NSCalendarsWriteOnlyAccessUsageDescription',
      'writeOnlyCalendarPermission',
      'add events to your calendars',
    ],
    reminders: ['NSRemindersFullAccessUsageDescription', 'remindersPermission', 'access your reminders'],
    contacts: ['NSContactsUsageDescription', 'contactsPermission', 'access your contacts'],
  };
  function usage(key) {
    const config = rt.manifest?.extra?.expoClient;
    const [plistKey, option, description] = usageKeys[key];
    const explicit = config?.ios?.infoPlist?.[plistKey];
    if (explicit !== undefined) return explicit;
    const packageName = key === 'contacts' ? 'expo-contacts' : 'expo-calendar';
    const plugin = config?.plugins?.find((p) => (Array.isArray(p) ? p[0] : p) === packageName);
    if (key === 'calendarWriteOnly' && !explicit && !(Array.isArray(plugin) && plugin[1]?.writeOnlyAccess))
      return usage('calendar');
    if (!plugin && config && key !== 'contacts') return false;
    const options = Array.isArray(plugin) ? plugin[1] || {} : {};
    if ((key === 'calendarWriteOnly' && !options.writeOnlyAccess) || (key === 'calendar' && options.writeOnlyAccess))
      return false;
    return options[option] ?? 'Allow $(PRODUCT_NAME) to ' + description;
  }
  function permission(key) {
    const value = usage(key) ? perms[key] || 'undetermined' : 'denied';
    const status =
      value === 'limited' || (key === 'calendarWriteOnly' && perms.calendar === 'granted') ? 'granted' : value;
    return {
      status,
      granted: status === 'granted',
      canAskAgain: status !== 'denied',
      expires: 'never',
      ...(key === 'contacts' && {
        accessPrivileges: value === 'limited' ? 'limited' : status === 'granted' ? 'all' : 'none',
      }),
    };
  }
  function setPermission(key, value) {
    perms[key] = value;
    access.write(perms);
  }
  function requestPermission(key) {
    if (permission(key).status !== 'undetermined') return Promise.resolve(permission(key));
    if (pending.has(key)) return pending.get(key);
    const name = rt.manifest?.extra?.expoClient?.name || 'This app';
    const label = {
      contacts: 'contacts',
      calendar: 'calendars',
      calendarWriteOnly: 'add calendar events',
      reminders: 'reminders',
    }[key];
    const choices = key === 'contacts' ? ['Allow Full Access', 'Allow Limited Access', 'Deny'] : ['Allow', 'Deny'];
    const promise = panel('Access to ' + label, String(usage(key)).replaceAll('$(PRODUCT_NAME)', name), choices)
      .then((choice) => {
        setPermission(
          key,
          choice === 'Allow Limited Access' ? 'limited' : choice.startsWith('Allow') ? 'granted' : 'denied',
        );
        return permission(key);
      })
      .finally(() => pending.delete(key));
    pending.set(key, promise);
    return promise;
  }
  const exception = (name, message) => coded(/^[A-Z_]+$/.test(name) ? name : errorCode(name), message);
  return {
    files,
    emitOn,
    coded: exception,
    usage,
    panel,
    input,
    store,
    perms,
    permission,
    requestPermission,
    setPermission,
  };
}

module.exports = { createContext, errorCode };
