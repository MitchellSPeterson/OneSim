import React, { useState } from 'react';
import { Pressable, Text, View, useColorScheme } from 'react-native';
import { requireOptionalNativeModule } from 'expo';
import * as Mail from 'expo-mail-composer';
import * as SMS from 'expo-sms';
import * as Contacts from 'expo-contacts/legacy';
import * as Calendar from 'expo-calendar/legacy';
import * as Speech from 'expo-speech';
import * as Print from 'expo-print';

const note = 'The atlas is ready.';
const html = '<h1>Field atlas</h1><p>The atlas is ready.</p>';
const contact = { contactType: 'person', firstName: 'Atlas', lastName: 'Example' };
const event = {
  title: 'OneSim atlas review',
  startDate: new Date('2030-05-04T12:00:00Z'),
  endDate: new Date('2030-05-04T13:00:00Z'),
};
async function contactRoundTrip() {
  const id = await Contacts.addContactAsync(contact);
  try {
    const found = await Contacts.getContactByIdAsync(id, [Contacts.Fields.FirstName, Contacts.Fields.LastName]);
    return [found.firstName, found.lastName].filter(Boolean).join(' ');
  } finally {
    await Contacts.removeContactAsync(id);
  }
}
async function calendarRoundTrip() {
  const calendar = await Calendar.getDefaultCalendarAsync();
  const id = await Calendar.createEventAsync(calendar.id, event);
  try {
    return (await Calendar.getEventAsync(id)).title;
  } finally {
    await Calendar.deleteEventAsync(id);
  }
}
const compose = () => Mail.composeAsync({ recipients: ['atlas@example.invalid'], subject: 'Field atlas', body: note });
const message = () => SMS.sendSMSAsync('2025550142', note);

async function oracle() {
  const cases = {
    mail: Mail.isAvailableAsync,
    clients: Mail.getClients,
    sms: SMS.isAvailableAsync,
    contacts: Contacts.getPermissionsAsync,
    calendar: Calendar.getCalendarPermissionsAsync,
    reminders: Calendar.getRemindersPermissionsAsync,
    contactsNext: () => !!requireOptionalNativeModule('ExpoContactsNext'),
    calendarNext: () => !!requireOptionalNativeModule('CalendarNext'),
    voices: Speech.getAvailableVoicesAsync,
    mailUnavailable: async () => ((await Mail.isAvailableAsync()) ? 'available' : compose()),
    smsUnavailable: async () => ((await SMS.isAvailableAsync()) ? 'available' : message()),
    syntheticContact: async () =>
      (await Contacts.getPermissionsAsync()).granted ? contactRoundTrip() : 'permission required',
    syntheticEvent: async () =>
      (await Calendar.getCalendarPermissionsAsync()).granted ? calendarRoundTrip() : 'permission required',
    nextContact: async () => {
      if (!(await Contacts.getPermissionsAsync()).granted) return 'permission required';
      const { Contact } = require('expo-contacts/next');
      const item = await Contact.create({ givenName: 'Atlas', familyName: 'Example' });
      try {
        return await item.getGivenName();
      } finally {
        await item.delete();
      }
    },
    nextEvent: async () => {
      if (!(await Calendar.getCalendarPermissionsAsync()).granted) return 'permission required';
      const { getDefaultCalendarSync } = require('expo-calendar/next');
      const item = await getDefaultCalendarSync().createEvent(event);
      try {
        return item.title;
      } finally {
        await item.delete();
      }
    },
    print: async () => (await Print.printToFileAsync({ html })).numberOfPages,
  };
  for (const [key, read] of Object.entries(cases)) {
    let value;
    try {
      value = await read();
    } catch (e) {
      value = { code: e.code, message: e.message };
    }
    console.log('Correspondence oracle', key, JSON.stringify(value));
  }
  return 'Oracle complete';
}
const pages = {
  Mail: {
    Availability: async () => ((await Mail.isAvailableAsync()) ? 'Mail available' : 'Mail unavailable'),
    Compose: async () => (await compose()).status,
  },
  SMS: {
    Availability: async () => ((await SMS.isAvailableAsync()) ? 'SMS available' : 'SMS unavailable'),
    Compose: async () => (await message()).result,
  },
  Contacts: {
    Request: async () => (await Contacts.requestPermissionsAsync()).status,
    'Test contact': contactRoundTrip,
    Pick: async () => ((await Contacts.presentContactPickerAsync()) ? 'Selected' : 'Cancelled'),
    'New contact': async () => {
      await Contacts.presentFormAsync(null, contact);
      return 'Closed';
    },
  },
  Calendar: {
    Request: async () => (await Calendar.requestCalendarPermissionsAsync()).status,
    'Test event': calendarRoundTrip,
    'Add with form': async () => (await Calendar.createEventInCalendarAsync(event)).action,
  },
  Speech: {
    Speak: () =>
      new Promise((resolve, reject) =>
        Speech.speak(note, {
          onDone: () => resolve('Reading complete'),
          onError: reject,
          onStopped: () => resolve('Stopped'),
        }),
      ),
  },
  Print: {
    'To file': async () => 'Pages · ' + (await Print.printToFileAsync({ html })).numberOfPages,
    Print: async () => {
      await Print.printAsync({ html });
      return 'Closed';
    },
    'Select printer': async () => (await Print.selectPrinterAsync()).name,
  },
};
export default function App() {
  const dark = useColorScheme() === 'dark';
  const [page, setPage] = useState(null);
  const [result, setResult] = useState('Ready');
  const fg = dark ? '#f1f4ed' : '#263b32';
  const button = (title, action) => (
    <Pressable
      key={title}
      accessibilityRole="button"
      onPress={action}
      style={{ paddingVertical: 10, borderBottomWidth: 1, borderBottomColor: dark ? '#42534a' : '#ccd4cc' }}
    >
      <Text style={{ color: fg, fontSize: 17 }}>{title}</Text>
    </Pressable>
  );
  const navigate = (next) => {
    setResult('Ready');
    setPage(next);
  };
  const run = async (fn) => {
    try {
      setResult(String(await fn()));
    } catch (e) {
      setResult(e.code || e.message);
    }
  };
  return (
    <View style={{ flex: 1, paddingTop: 92, paddingHorizontal: 30, backgroundColor: dark ? '#182720' : '#f5f7f1' }}>
      <Text style={{ fontSize: 30, fontWeight: '600', color: fg, marginBottom: 20 }}>{page || 'Correspondence'}</Text>
      {page
        ? Object.entries(pages[page]).map(([title, fn]) => button(title, () => run(fn)))
        : Object.keys(pages).map((title) => button(title, () => navigate(title)))}
      {page ? button('Back', () => navigate(null)) : button('Oracle', () => run(oracle))}
      <Text style={{ marginTop: 24, color: fg }}>{result}</Text>
    </View>
  );
}
