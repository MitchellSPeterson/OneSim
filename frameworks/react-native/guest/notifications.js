// Session-scoped iOS notification center. OS records survive guest reloads;
// listeners, banner actions and the last response belong to a worker.
const fs = require('node:fs');
const path = require('node:path');
const { compileTrigger } = require('./trigger-calendar.js');
const copy = (value) => JSON.parse(JSON.stringify(value));
// Bridge records have own keys for optional trigger fields even when their
// values are undefined (and consequently omitted in JSON persistence).
function requestRecord(request) {
  const record = copy(request);
  if (record.trigger)
    record.trigger = { payload: undefined, region: undefined, seconds: undefined, ...record.trigger };
  if (record.trigger?.dateComponents)
    record.trigger.dateComponents = { calendar: undefined, ...record.trigger.dateComponents };
  return record;
}
const notificationRecord = (n) => ({ date: n.date, request: requestRecord(n.request) });
const responseRecord = (r) => r && { ...r, notification: notificationRecord(r.notification) };
const defaults = { shouldShowList: true, shouldShowBanner: true, shouldSetBadge: true, shouldPlaySound: true };
const authNames = ['notDetermined', 'denied', 'authorized', 'provisional', 'ephemeral'];
function serializeContent(c, files) {
  const text = Object.fromEntries(
    ['title', 'subtitle', 'body', 'launchImageName', 'categoryIdentifier', 'threadIdentifier'].map((k) => [
      k,
      c[k] || null,
    ]),
  );
  const sound = c.sound;
  return {
    ...text,
    badge: c.badge ?? null,
    data: c.data ?? {},
    attachments: (c.attachments || [])
      .filter((a) => {
        const info = files?.methods.info(a.url);
        return info?.exists && !info.isDirectory;
      })
      .map((a) => ({ identifier: a.identifier, url: a.url, type: a.typeHint ?? null })),
    targetContentIdentifier: null,
    interruptionLevel: c.interruptionLevel ?? 'active',
    sound:
      sound === false
        ? null
        : typeof sound !== 'string'
          ? 'default'
          : ['default', 'defaultCritical', 'defaultRingtone'].includes(sound)
            ? sound
            : 'custom',
  };
}
function category(identifier, actions, options) {
  return {
    identifier,
    actions: actions
      .filter((a) => a.identifier != null && a.buttonTitle != null)
      .map((a) => ({
        identifier: a.identifier,
        buttonTitle: a.buttonTitle,
        options: {
          isDestructive: false,
          isAuthenticationRequired: false,
          opensAppToForeground: false,
          ...a.options,
        },
        textInput: a.textInput
          ? { title: a.buttonTitle, placeholder: '', submitButtonTitle: '', ...a.textInput }
          : null,
      })),
    options: {
      allowInCarPlay: false,
      categorySummaryFormat: '',
      customDismissAction: false,
      intentIdentifiers: [],
      previewPlaceholder: '',
      showTitle: false,
      showSubtitle: false,
      ...options,
      allowAnnouncement: false,
    },
  };
}
module.exports = function notifications(rt, h, moduleFor, actionId, files) {
  const { cfg, node, sendEvent, unsupported } = h;
  const file = path.join(cfg.dataDir, 'notifications.json');
  const state = {
    auth: 0,
    settings: {},
    badge: 0,
    pending: [],
    delivered: [],
    categories: [],
    tasks: [],
    handling: [],
  };
  if (fs.existsSync(file)) Object.assign(state, JSON.parse(fs.readFileSync(file, 'utf8')));
  const save = () => {
    fs.writeFileSync(file + '.tmp', JSON.stringify(state));
    fs.renameSync(file + '.tmp', file);
  };
  const coded = (code, message) => Object.assign(Error(message), { code });
  const entry = (name, methods, events = []) => ({
    name,
    methods,
    events,
    kind: 'expo',
    package: 'expo-notifications',
    status: 'implemented',
  });
  const tasks = require('./notification-tasks.js')({ state, save, rt, node, moduleFor, entry, coded, sendEvent });
  const handler = 'ExpoNotificationsHandlerModule',
    emitter = 'ExpoNotificationsEmitter';
  let timer,
    prompt,
    last = null,
    pendingResponse = null,
    tokenReject;
  const handlers = new Map(),
    banners = new Map();
  function settings() {
    const enabled = state.auth >= 2,
      supported = state.auth !== 0;
    return {
      status: state.auth,
      allowsDisplayInNotificationCenter: supported ? enabled : null,
      allowsDisplayOnLockScreen: supported ? enabled : null,
      allowsAlert: supported ? enabled : null,
      allowsSound: supported ? enabled : null,
      allowsBadge: supported ? enabled : null,
      allowsDisplayInCarPlay: null,
      allowsCriticalAlerts: null,
      allowsAnnouncements: supported ? false : null,
      alertStyle: enabled ? 1 : 0,
      allowsPreviews: 1,
      providesAppNotificationSettings: false,
      ...state.settings,
    };
  }
  const permission = () => ({
    status: state.auth === 2 ? 'granted' : state.auth === 1 ? 'denied' : 'undetermined',
    granted: state.auth === 2,
    canAskAgain: state.auth !== 1,
    expires: 'never',
    ios: settings(),
  });
  function authorize(status, options = {}) {
    state.auth = status;
    state.settings = {};
    if (status >= 2) {
      if (!Object.values(options).some(Boolean))
        options = { allowAlert: true, allowBadge: true, allowSound: true };
      for (const k of ['Alert', 'Badge', 'Sound']) state.settings['allows' + k] = !!options['allow' + k];
      state.settings.providesAppNotificationSettings = !!options.provideAppNotificationSettings;
      state.settings.alertStyle = options.allowAlert ? 1 : 0;
      if (status === 3)
        Object.assign(state.settings, {
          alertStyle: 0,
          allowsAlert: false,
          allowsSound: false,
          allowsBadge: false,
          allowsDisplayOnLockScreen: false,
        });
    }
    save();
  }
  function removeBanner(id) {
    const b = banners.get(id);
    if (!b) return;
    node.clearTimeout(b.timer);
    const idx = rt.alerts.indexOf(b);
    if (idx !== -1) rt.alerts.splice(idx, 1);
    banners.delete(id);
    rt.scheduleEmit();
  }
  function dismiss(id) {
    state.delivered = state.delivered.filter((n) => n.request.identifier !== id);
    removeBanner(id);
    save();
  }
  function respond({ id, action = 'expo.modules.notifications.actions.DEFAULT', userText, launch }) {
    const notification = banners.get(id)?.notification ?? state.delivered.find((n) => n.request.identifier === id);
    if (!notification) return;
    const cat = state.categories.find((c) => c.identifier === notification.request.content.categoryIdentifier);
    const choice = cat?.actions.find((a) => a.identifier === action);
    if (
      action !== 'expo.modules.notifications.actions.DEFAULT' &&
      !choice &&
      !(action === 'com.apple.UNNotificationDismissActionIdentifier' && cat?.options.customDismissAction)
    )
      return;
    if (
      launch ??
      (choice ? choice.options.opensAppToForeground : action === 'expo.modules.notifications.actions.DEFAULT')
    )
      if (rt.appState !== 'active') {
        rt.setAppState('inactive');
        rt.setAppState('active');
      }
    last = { actionIdentifier: action, notification, ...(choice?.textInput && userText ? { userText } : {}) };
    dismiss(id);
    if (launch === true) {
      rt.reload('notification response', {
        appState: 'active',
        module: 'notifications',
        state: { launchResponse: last },
      });
    } else moduleFor(emitter).emit('onDidReceiveNotificationResponse', responseRecord(last));
  }
  function showBanner(notification) {
    const { identifier: id, content } = notification.request;
    removeBanner(id);
    const action = actionId(),
      prefix = 'notification-content#' + action;
    const lines = [
      [rt.manifest?.extra?.expoClient?.name || 'Notification', 'caption'],
      [content.title, 'headline'],
      [content.subtitle, 'subheadline'],
      [content.body, 'body'],
    ].filter(([text]) => text);
    const layer = {
      kind: 'banner',
      action,
      content: {
        kind: 'vstack',
        id: prefix,
        alignment: 'leading',
        spacing: 3,
        children: lines.map(([text, style], i) => ({
          kind: 'text',
          id: prefix + '-' + i,
          text,
          modifiers: [{ font: { style } }, { lineLimit: { max: style === 'body' ? 2 : 1 } }],
        })),
      },
    };
    const banner = {
      kind: 'banner',
      layer,
      notification,
      run: new Map([[action, () => respond({ id })]]),
      timer: node.setTimeout(() => removeBanner(id), 5000),
    };
    banners.set(id, banner);
    rt.alerts.unshift(banner);
    rt.scheduleEmit();
  }
  function expand(banner) {
    const { identifier: id, content } = banner.notification.request;
    const cat = state.categories.find((c) => c.identifier === content.categoryIdentifier);
    if (banner.expanded || !cat) return;
    banner.expanded = true;
    node.clearTimeout(banner.timer);
    const children = banner.layer.content.children;
    const button = (name, destructive, cb) => {
      const action = actionId();
      banner.run.set(action, cb);
      children.push({
        kind: 'button',
        id: 'notification-button#' + action,
        action,
        ...(destructive ? { role: 'destructive' } : {}),
        label: { kind: 'text', id: 'notification-label#' + action, text: name },
      });
    };
    for (const a of cat.actions) {
      let field;
      if (a.textInput) {
        field = {
          kind: 'text_field',
          id: 'notification-input#' + actionId(),
          field: actionId() + 1,
          placeholder: a.textInput.placeholder,
          text: '',
          input_style: 'rounded_border',
        };
        children.push(field);
      }
      button(a.textInput?.submitButtonTitle || a.buttonTitle, a.options.isDestructive, () =>
        respond({ id, action: a.identifier, userText: field?.text }),
      );
    }
    if (cat.options.customDismissAction)
      button('Dismiss', false, () => respond({ id, action: 'com.apple.UNNotificationDismissActionIdentifier' }));
    rt.scheduleEmit();
  }
  function gesture(m) {
    const banner = Array.from(banners.values()).find((b) =>
      m.targets?.some((t) => t.key === 'notification#' + b.layer.action),
    );
    if (!banner) return;
    if (m.phase === 'start') {
      banner.touch = { time: m.time, y: m.points[0][1], held: false };
      return;
    }
    const touch = banner.touch;
    if (!touch) return;
    const dy = (m.points[0]?.[1] ?? touch.y) - touch.y;
    if (m.phase === 'cancel') {
      banner.touch = null;
      return;
    }
    if (dy < -24) {
      removeBanner(banner.notification.request.identifier);
      return;
    }
    if (!touch.held && m.time - touch.time >= 500 && Math.abs(dy) < 10) {
      touch.held = true;
      expand(banner);
    }
    if (m.phase === 'end') {
      banner.touch = null;
      if (!touch.held && Math.abs(dy) < 10) respond({ id: banner.notification.request.identifier });
    }
  }
  function input(field, value) {
    for (const banner of banners.values()) {
      const node = banner.layer.content.children.find((c) => c.field === field);
      if (node) {
        node.text = value;
        rt.scheduleEmit();
        return true;
      }
    }
    return false;
  }
  function present(n, behavior, visible = true) {
    if (state.auth < 2) return;
    const s = settings(),
      id = n.request.identifier,
      c = n.request.content;
    if ((behavior.shouldShowList || behavior.shouldShowAlert) && s.allowsDisplayInNotificationCenter)
      state.delivered = state.delivered.filter((x) => x.request.identifier !== id).concat(n);
    if (behavior.shouldSetBadge && s.allowsBadge && c.badge != null && c.badge >= 0) state.badge = c.badge;
    if (visible && (behavior.shouldShowBanner || behavior.shouldShowAlert) && s.allowsAlert && state.auth !== 3)
      showBanner(n);
    save();
    if (visible && behavior.shouldPlaySound && s.allowsSound && c.sound)
      sendEvent('notification.presented', { identifier: id, sound: c.sound });
  }
  function handle(id, behavior) {
    const task = handlers.get(id);
    if (!task)
      throw coded(
        'ERR_NOTIFICATION_HANDLED',
        'Failed to handle notification ' + id + ' because it has already been handled',
      );
    node.clearTimeout(task.timer);
    handlers.delete(id);
    state.handling = state.handling.filter((n) => n.request.identifier !== id);
    present(task.notification, behavior);
    save();
  }
  function deliver(n, offline) {
    if (state.auth < 2) return;
    if (offline || rt.appState !== 'active') return present(n, defaults, !offline);
    const id = n.request.identifier;
    moduleFor(emitter).emit('onDidReceiveNotification', notificationRecord(n));
    if (!moduleFor(handler).listenerCount('onHandleNotification')) return;
    if (handlers.has(id)) handle(id, defaults);
    const timeout = node.setTimeout(() => {
      handle(id, defaults);
      moduleFor(handler).emit('onHandleNotificationTimeout', { id, notification: notificationRecord(n) });
    }, 3000);
    handlers.set(id, { notification: n, timer: timeout });
    state.handling.push(n);
    save();
    moduleFor(handler).emit('onHandleNotification', { id, notification: notificationRecord(n) });
  }
  function fire(item, offline = false) {
    if (!item) return;
    const now = Date.now();
    if (item.request.trigger?.repeats) {
      const step = item.request.trigger.seconds * 1000;
      item.due = step
        ? item.due + Math.max(1, Math.floor((now - item.due) / step) + 1) * step
        : compileTrigger(item.spec, Math.max(now, item.due)).due;
    } else state.pending = state.pending.filter((r) => r !== item);
    save();
    deliver({ date: now / 1000, request: item.request }, offline);
  }
  const next = () => state.pending.filter((r) => r.due != null).sort((a, b) => a.due - b.due)[0];
  function arm() {
    if (timer != null) node.clearTimeout(timer);
    const first = next();
    if (first)
      timer = node.setTimeout(
        () => {
          if (first.due <= Date.now()) fire(first);
          arm();
        },
        Math.min(2147483647, Math.max(0, first.due - Date.now())),
      );
  }
  // Reconcile interrupted handlers and overdue requests before attaching the new bundle.
  for (const n of state.handling.splice(0)) present(n, defaults, false);
  for (const item of state.pending.slice()) if (item.due != null && item.due <= Date.now()) fire(item, true);
  arm();
  return {
    gesture,
    input,
    entries: [
      entry('ExpoNotificationScheduler', {
        async getNextTriggerDateAsync(spec) {
          if (!spec)
            throw coded(
              'ERR_ARGUMENT_CAST',
              "The 1st argument cannot be cast to type [Hashable: Any]\n→ Caused by: Cannot cast from JavaScript value of kind 'null' to Dictionary<AnyHashable, Any>",
            );
          try {
            return compileTrigger(spec).due;
          } catch {
            throw coded('ERR_NOTIFICATIONS_INVALID_CALENDAR_TRIGGER', 'Invalid trigger specification');
          }
        },
        async scheduleNotificationAsync(identifier, c, spec) {
          let compiled;
          try {
            compiled = compileTrigger(spec);
          } catch (e) {
            throw coded('ERR_NOTIFICATIONS_FAILED_TO_SCHEDULE', 'Failed to schedule notification, ' + e.message);
          }
          if (state.auth < 2)
            throw coded(
              'ERR_NOTIFICATIONS_FAILED_TO_SCHEDULE',
              'Failed to schedule notification, Error Domain=UNErrorDomain Code=2003 "Repository could not save notification. Source is not authorized." UserInfo={NSLocalizedDescription=Repository could not save notification. Source is not authorized., UNAuthorizationStatus=Denied}',
            );
          const trigger = compiled.trigger;
          const content = serializeContent(c, files);
          if (content.sound === 'custom') {
            const plugins = rt.manifest?.extra?.expoClient?.plugins ?? [];
            const sounds =
              plugins.find((p) => Array.isArray(p) && p[0] === 'expo-notifications')?.[1]?.sounds ?? [];
            if (!sounds.some((path) => path.split('/').at(-1) === c.sound))
              h.log?.("expo-notifications: Custom sound '" + c.sound + "' not found in native app.");
          }
          const request = copy({ identifier, content, trigger });
          state.pending = state.pending.filter((r) => r.request.identifier !== identifier);
          state.pending.push({ request, spec, due: compiled.due });
          // UNUserNotificationCenter retains the latest 64 accepted requests.
          state.pending = state.pending.slice(-64);
          save();
          arm();
          return identifier;
        },
        async getAllScheduledNotificationsAsync() {
          return state.pending.map((r) => requestRecord(r.request));
        },
        async cancelScheduledNotificationAsync(id) {
          state.pending = state.pending.filter((r) => r.request.identifier !== id);
          save();
          arm();
        },
        async cancelAllScheduledNotificationsAsync() {
          state.pending = [];
          save();
          arm();
        },
      }),
      entry('ExpoNotificationPermissionsModule', {
        async getPermissionsAsync() {
          return permission();
        },
        async requestPermissionsAsync(options = {}) {
          if (prompt) return prompt;
          if (state.auth === 1) return permission();
          if (state.auth === 2 || state.auth === 4) {
            for (const k of ['Alert', 'Badge', 'Sound'])
              if (options['allow' + k]) state.settings['allows' + k] = true;
            if (options.allowAlert) state.settings.alertStyle = 1;
            if (options.provideAppNotificationSettings) state.settings.providesAppNotificationSettings = true;
            save();
            return permission();
          }
          if (options.allowProvisional) {
            authorize(3, options);
            return permission();
          }
          prompt = new Promise((resolve) => {
            const run = new Map();
            const buttons = ['Skip', 'Allow'].map((text, index) => {
              const action = actionId();
              run.set(action, () => {
                authorize(index ? 2 : 1, options);
                prompt = null;
                resolve(permission());
              });
              return {
                kind: 'button',
                id: 'access-button#' + action,
                action,
                label: { kind: 'text', id: 'access-label#' + action, text },
              };
            });
            const app = rt.manifest?.extra?.expoClient?.name || 'this app';
            const layer = {
              kind: 'notificationPermission',
              content: {
                kind: 'vstack',
                id: 'access-panel',
                alignment: 'leading',
                spacing: 12,
                children: [
                  { kind: 'text', id: 'access-title', text: 'Notification access' },
                  {
                    kind: 'text',
                    id: 'access-message',
                    text: 'Allow ' + app + ' to show notifications in OneSim?',
                  },
                  { kind: 'hstack', id: 'access-actions', spacing: 24, children: buttons },
                ],
              },
            };
            rt.alerts.push({ kind: 'notificationPermission', layer, run });
            rt.scheduleEmit();
          });
          return prompt;
        },
      }),
      entry('ExpoNotificationPresenter', {
        async getPresentedNotificationsAsync() {
          return state.delivered.map(notificationRecord);
        },
        async dismissNotificationAsync(id) {
          dismiss(id);
        },
        async dismissAllNotificationsAsync() {
          state.delivered = [];
          for (const id of banners.keys()) removeBanner(id);
          save();
        },
      }),
      entry(
        handler,
        {
          async handleNotificationAsync(id, behavior) {
            handle(id, behavior);
          },
        },
        ['onHandleNotification', 'onHandleNotificationTimeout'],
      ),
      entry(
        emitter,
        {
          addListener(name, fn) {
            const sub = Object.getPrototypeOf(this).addListener.call(this, name, fn);
            if (name === 'onDidReceiveNotificationResponse' && pendingResponse) {
              const response = responseRecord(pendingResponse);
              pendingResponse = null;
              node.setImmediate(() => this.emit(name, response));
            }
            return sub;
          },
          getLastNotificationResponse() {
            return responseRecord(last);
          },
          clearLastNotificationResponse() {
            last = pendingResponse = null;
          },
        },
        ['onDidReceiveNotification', 'onDidReceiveNotificationResponse', 'onDidClearNotificationResponse'],
      ),
      entry('ExpoBadgeModule', {
        async getBadgeCountAsync() {
          return state.badge;
        },
        async setBadgeCountAsync(n) {
          if (!settings().allowsBadge) return false;
          if (!Number.isInteger(n) || n < 0) throw coded('ERR_UNEXPECTED', 'Badge count is invalid');
          state.badge = n;
          save();
          return true;
        },
      }),
      entry('ExpoNotificationCategoriesModule', {
        async getNotificationCategoriesAsync() {
          return copy(state.categories);
        },
        async setNotificationCategoryAsync(id, actions, options) {
          const c = category(id, actions, options);
          state.categories = state.categories.filter((r) => r.identifier !== id).concat(copy(c));
          save();
          return c;
        },
        async deleteNotificationCategoryAsync(id) {
          const before = state.categories.length;
          state.categories = state.categories.filter((c) => c.identifier !== id);
          save();
          return before !== state.categories.length;
        },
      }),
      entry('ExpoBackgroundNotificationTasksModule', tasks.remote),
      entry('NotificationsServerRegistrationModule', {
        async getInstallationIdAsync() {
          if (!state.installation) {
            state.installation = node.randomUUID().toUpperCase();
            save();
          }
          return state.installation;
        },
        async setRegistrationInfoAsync(info) {
          state.registration = info;
          save();
        },
        async getRegistrationInfoAsync() {
          return state.registration ?? null;
        },
      }),
      entry(
        'ExpoPushTokenManager',
        {
          getDevicePushTokenAsync() {
            tokenReject?.(coded('E_PROMISE_REPLACED', 'A newer push token request replaced this request.'));
            return new Promise((resolve, reject) => {
              tokenReject = reject;
              node.setImmediate(() => {
                if (tokenReject === reject) {
                  tokenReject = null;
                  reject(unsupported('ExpoPushTokenManager', 'getDevicePushTokenAsync', 'expo-notifications'));
                }
              });
            });
          },
          async unregisterForNotificationsAsync() {},
        },
        ['onDevicePushToken'],
      ),
      ...tasks.entries,
    ],
    simulators: {
      backgroundtask: tasks.simulate,
      notifications(s, replay) {
        if (replay) return;
        if (s.launchResponse) last = pendingResponse = copy(s.launchResponse);
        const status = authNames.indexOf(s.authorization);
        if (status >= 0) authorize(status);
        if (s.settings) {
          Object.assign(state.settings, s.settings);
          save();
        }
        if (s.fire != null) {
          fire(s.fire === 'next' ? next() : state.pending.find((r) => r.request.identifier === s.fire));
          arm();
        }
        if (s.respond) respond(s.respond);
        if (s.dismiss != null) dismiss(s.dismiss);
        if (s.push) {
          if (s.launch === 'background')
            return rt.reload('background notification', {
              appState: 'background',
              module: 'notifications',
              state: { push: s.push, identifier: s.identifier },
            });
          const aps = s.push.aps || {},
            alert = typeof aps.alert === 'string' ? { body: aps.alert } : aps.alert || {};
          tasks.push(s.push);
          if (aps.alert || aps.badge != null || aps.sound) {
            const content = serializeContent({
              ...alert,
              data: s.push.body,
              badge: aps.badge,
              sound: aps.sound ?? false,
              categoryIdentifier: aps.category,
              threadIdentifier: aps['thread-id'],
              interruptionLevel: aps['interruption-level'],
            });
            content.data = typeof s.push.body === 'object' ? s.push.body : null;
            deliver({
              date: Date.now() / 1000,
              request: {
                identifier: s.identifier ?? node.randomUUID(),
                content,
                trigger: {
                  type: 'push',
                  class: 'UNPushNotificationTrigger',
                  payload: s.push,
                  repeats: false,
                  dateComponents: null,
                },
              },
            });
          }
        }
      },
    },
  };
};
