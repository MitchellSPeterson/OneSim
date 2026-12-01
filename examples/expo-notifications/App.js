import React, { useEffect, useState } from 'react';
import { View, Text, Pressable, useColorScheme } from 'react-native';
import * as N from 'expo-notifications';
import * as T from 'expo-task-manager';
import * as B from 'expo-background-task';

const task = 'dispatch-refresh';
T.defineTask(task, async () => {
  console.log('Dispatch task executed');
  return B.BackgroundTaskResult.Success;
});
N.setNotificationHandler({
  handleNotification: async () => ({
    shouldShowBanner: true,
    shouldShowList: true,
    shouldPlaySound: false,
    shouldSetBadge: true,
  }),
});
const content = {
  title: 'Evening edition',
  body: 'Your reading list is ready.',
  categoryIdentifier: 'edition',
  data: { edition: 1 },
};
const trigger = { type: 'calendar', year: 2030, month: 11, day: 12, hour: 18, timezone: 'UTC' };

async function oracle() {
  const cases = {
    gap: { year: 2030, month: 3, day: 10, hour: 2, minute: 30 },
    fold: { year: 2030, month: 11, day: 3, hour: 1, minute: 30 },
    ordinal: { year: 2030, month: 4, weekday: 2, weekdayOrdinal: 2 },
    week: { year: 2030, weekOfYear: 3, weekday: 2 },
    impossible: { year: 2030, month: 2, day: 30 },
    empty: {},
  };
  const result = { permissions: await N.getPermissionsAsync() };
  for (const [name, fields] of Object.entries(cases)) {
    try {
      result[name] = await N.getNextTriggerDateAsync({
        type: 'calendar',
        timezone: 'America/New_York',
        ...fields,
      });
    } catch (e) {
      result[name] = [e.code, e.message];
    }
  }
  console.log('Dispatch oracle', JSON.stringify(result));
  return JSON.stringify(result);
}

export default function App() {
  const [result, show] = useState('Ready');
  const dark = useColorScheme() === 'dark';
  useEffect(() => {
    const received = N.addNotificationReceivedListener((n) =>
      console.log('Dispatch received', n.request.identifier),
    );
    const showResponse = (r) =>
      show(r.userText ? 'Reply · ' + r.userText : 'Opened · ' + r.notification.request.content.title);
    const last = N.getLastNotificationResponse();
    if (last) {
      showResponse(last);
      N.clearLastNotificationResponse();
    }
    const response = N.addNotificationResponseReceivedListener((r) => {
      console.log('Dispatch response event');
      showResponse(r);
    });
    return () => {
      received.remove();
      response.remove();
    };
  }, []);
  const commands = {
    Schedule: async () => {
      await N.scheduleNotificationAsync({ identifier: 'dispatch-edition', content, trigger });
      const pending = await N.getAllScheduledNotificationsAsync();
      return 'Scheduled · ' + pending.find((n) => n.identifier === 'dispatch-edition').content.title;
    },
    Category: async () => {
      const c = await N.setNotificationCategoryAsync('edition', [
        { identifier: 'read', buttonTitle: 'Read now' },
        {
          identifier: 'reply',
          buttonTitle: 'Reply',
          textInput: { placeholder: 'Your reply', submitButtonTitle: 'Send' },
        },
      ]);
      return 'Edition action · ' + c.actions[0].buttonTitle;
    },
    Permissions: async () => 'Access · ' + (await N.getPermissionsAsync()).status,
    Request: async () => 'Access · ' + (await N.requestPermissionsAsync()).status,
    Deliver: async () => {
      await N.scheduleNotificationAsync({ identifier: 'dispatch-now', content, trigger: null });
      return 'Sent · Evening edition';
    },
    Delivered: async () => 'In notification center · ' + (await N.getPresentedNotificationsAsync()).length,
    Register: async () => {
      await B.registerTaskAsync(task, { minimumInterval: 15 });
      return 'Registered · ' + (await T.isTaskRegisteredAsync(task));
    },
    Oracle: oracle,
  };
  const ink = dark ? '#eef2ef' : '#172b26';
  return (
    <View
      style={{ flex: 1, paddingTop: 104, paddingHorizontal: 28, backgroundColor: dark ? '#14231f' : '#f5f7f3' }}
    >
      <Text style={{ color: ink, fontSize: 32, fontWeight: '700' }}>Dispatch</Text>
      <Text testID="result" style={{ color: ink, fontSize: 17, marginTop: 12, marginBottom: 20 }}>
        {result}
      </Text>
      {Object.entries(commands).map(([name, run]) => (
        <Pressable
          key={name}
          testID={name}
          onPress={() => run().then(show, (e) => show(String(e.message)))}
          style={{
            height: 42,
            justifyContent: 'center',
            borderBottomWidth: 1,
            borderColor: dark ? '#384940' : '#ccd5ce',
          }}
        >
          <Text style={{ color: ink, fontSize: 16 }}>{name}</Text>
        </Pressable>
      ))}
    </View>
  );
}
