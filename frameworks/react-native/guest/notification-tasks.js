// One simulated processing request services all registered background-task consumers.
module.exports = function tasks({ state, save, rt, node, moduleFor, entry, coded, sendEvent }) {
  const eventName = 'TaskManager.executeTask',
    queued = [],
    running = new Map();
  const bg = 'backgroundTask',
    remote = 'remote-notification';
  const rows = () => state.tasks;
  const find = (name) => rows().find((row) => row.taskName === name);
  const plan = () => {
    state.workerDue = rows().some((row) => row.taskType === bg)
      ? Date.now() + (state.workerMinutes ?? 720) * 60000
      : null;
  };
  if (state.inFlight?.length) {
    for (const [eventId, record] of state.inFlight)
      sendEvent('task.finished', { eventId, taskName: record.taskName, result: 'failed' });
    state.inFlight = [];
    plan();
    save();
  }
  function configured(type) {
    if (type === bg && state.backgroundStatus === 'restricted')
      throw coded('BackgroundTasksRestricted', 'Background tasks are restricted.');
    const config = rt.manifest?.extra?.expoClient || {};
    const plugins = config.plugins || [];
    if (
      type === bg &&
      (config.ios?.infoPlist?.UIBackgroundModes?.includes('processing') ||
        plugins.some((p) => (Array.isArray(p) ? p[0] : p) === 'expo-background-task'))
    )
      return;
    if (
      type === remote &&
      (config.ios?.infoPlist?.UIBackgroundModes?.includes(remote) ||
        plugins.some((p) => p[0] === 'expo-notifications' && p[1]?.enableBackgroundRemoteNotifications))
    )
      return;
    throw coded(
      type === bg ? 'BackgroundTasksNotConfigured' : 'E_BACKGROUND_REMOTE_NOTIFICATIONS_DISABLED',
      'App configuration is missing the required iOS background mode.',
    );
  }
  function remove(name, type) {
    const row = find(name);
    if (!row) throw coded('E_TASK_NOT_FOUND', `Task '${name}' not found for app ID 'mainApplication'.`);
    if (type && row.taskType !== type)
      throw coded('E_INVALID_TASK_CONSUMER', 'Task is registered with a different consumer.');
    state.tasks = rows().filter((r) => r !== row);
    if (row.taskType === bg) plan();
    save();
  }
  const registration = (type) => ({
    async registerTaskAsync(taskName, options = {}) {
      configured(type);
      const existing = find(taskName);
      state.tasks = rows()
        .filter((r) => r !== existing)
        .concat({ taskName, taskType: type, options: JSON.parse(JSON.stringify(options)) });
      if (type === bg) {
        if (Number.isInteger(options.minimumInterval)) state.workerMinutes = options.minimumInterval;
        plan();
      } else if (existing?.taskType === bg) plan();
      save();
    },
    async unregisterTaskAsync(name) {
      if (type === bg) configured(type);
      remove(name, type);
    },
  });
  function flush() {
    const mod = moduleFor('ExpoTaskManager');
    if (mod.listenerCount(eventName))
      for (const body of queued.splice(0)) {
        if (running.has(body.executionInfo.eventId)) mod.emit(eventName, body);
      }
  }
  function execute(type, data) {
    for (const { taskName } of rows().filter((r) => r.taskType === type)) {
      const eventId = node.randomUUID();
      running.set(eventId, { taskName, type });
      queued.push({ data, error: null, executionInfo: { taskName, eventId, appState: rt.appState } });
    }
    state.inFlight = Array.from(running);
    save();
    flush();
  }
  function finish(eventId, result) {
    const record = running.get(eventId);
    if (!record) return;
    running.delete(eventId);
    sendEvent('task.finished', { eventId, taskName: record.taskName, result });
    if (record.type === bg && !Array.from(running.values()).some((r) => r.type === bg)) {
      plan();
    }
    state.inFlight = Array.from(running);
    save();
  }
  function simulate(s, replay) {
    if (replay) return;
    if (['available', 'restricted'].includes(s.status)) {
      state.backgroundStatus = s.status;
      save();
    }
    if (!s.run && !s.expire) return;
    const due = state.workerDue != null && Date.now() >= state.workerDue;
    if (
      state.workerDue != null &&
      state.backgroundStatus !== 'restricted' &&
      (s.run === 'now' || (s.run === 'due' && due)) &&
      !Array.from(running.values()).some((r) => r.type === bg)
    ) {
      if (s.launch === 'background')
        return rt.reload('background task', {
          appState: 'background',
          module: 'backgroundtask',
          state: { ...s, launch: undefined },
        });
      execute(bg, {});
    }
    if (s.expire) for (const [id, r] of running) if (r.type === bg) finish(id, 'failed');
  }
  return {
    simulate,
    remote: registration(remote),
    push(payload) {
      const { aps, ...data } = payload;
      if (!aps?.['content-available']) return;
      if (typeof data.body === 'string') data.dataString = data.body;
      else if (data.body && typeof data.body === 'object') data.dataString = JSON.stringify(data.body);
      if (aps.category) data.categoryId = aps.category;
      if (aps['thread-id']) data.threadIdentifier = aps['thread-id'];
      execute(remote, { data, aps, notification: aps.alert ?? null });
    },
    entries: [
      {
        ...entry(
          'ExpoTaskManager',
          {
            async isAvailableAsync() {
              return true;
            },
            async getRegisteredTasksAsync() {
              return JSON.parse(JSON.stringify(rows()));
            },
            async getTaskOptionsAsync(name) {
              return JSON.parse(JSON.stringify(find(name)?.options ?? null));
            },
            async isTaskRegisteredAsync(name) {
              return !!find(name);
            },
            async unregisterTaskAsync(name) {
              remove(name);
            },
            async unregisterAllTasksAsync() {
              state.tasks = [];
              plan();
              save();
            },
            async notifyTaskFinishedAsync(name, { eventId, result }) {
              const record = running.get(eventId);
              if (record?.taskName !== name) return;
              let outcome = 'noData';
              if (result === 2) outcome = 'failed';
              else if (record.type === bg ? Number.isInteger(result) : result === 0) outcome = 'newData';
              finish(eventId, outcome);
            },
            addListener(name, fn) {
              const sub = Object.getPrototypeOf(this).addListener.call(this, name, fn);
              node.setImmediate(flush);
              return sub;
            },
          },
          [eventName],
        ),
        package: 'expo-task-manager',
        constants: { EVENT_NAME: eventName },
      },
      {
        ...entry(
          'ExpoBackgroundTask',
          {
            ...registration(bg),
            async getStatusAsync() {
              return state.backgroundStatus === 'restricted' ? 1 : 2;
            },
            async triggerTaskWorkerForTestingAsync() {
              simulate({ run: 'now' });
              return null;
            },
          },
          ['onTasksExpired'],
        ),
        package: 'expo-background-task',
      },
    ],
  };
};
