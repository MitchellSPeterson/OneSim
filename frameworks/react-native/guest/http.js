'use strict';
const { Buffer } = require('node:buffer');

// RN replaces globals required by Node's fetch. Keep HTTP in the supervisor and deliver
// its response to the guest worker. Incremental file transfers acknowledge each chunk
// so a busy worker cannot accumulate the entire file in its message queue.
function createFetch(send) {
  const requests = new Map();
  let sequence = 0;

  function request(url, init = {}) {
    const id = ++sequence;
    const promise = new Promise((resolve, reject) => {
      const state = { chunks: [], init, resolve, reject };
      state.done = new Promise((res, rej) => { state.finish = res; state.fail = rej; });
      state.done.catch(() => {});
      requests.set(id, state);
      const { method, headers, redirect, body, upload } = init;
      send({ type: '__fetch', id, url, method, headers, redirect, body, upload, incrementalFile: !!init.onHead });
    });
    promise.abort = () => send({ type: '__fetchAbort', id });
    return promise;
  }

  function receive(message) {
    const { id, type } = message;
    const state = requests.get(id);
    if (!state) return;
    try {
      switch (type) {
        case '__fetchHead': {
          const { status, statusText, url, redirected, headers } = message;
          const response = {
            status, statusText, url, redirected, headers, done: state.done,
            abort: () => send({ type: '__fetchAbort', id }),
            get: (name) => headers.find(([key]) => key === String(name).toLowerCase())?.[1] ?? null,
          };
          state.init.onHead?.(response);
          state.resolve(response);
          break;
        }
        case '__fetchChunk': {
          const chunk = Buffer.from(message.data);
          if (state.init.onChunk) state.init.onChunk(chunk);
          else state.chunks.push(chunk);
          if (state.init.onHead) send({ type: '__fetchNext', id });
          break;
        }
        case '__fetchUploadProgress':
          state.init.onUploadProgress?.(message.sent, message.total);
          break;
        case '__fetchEnd':
          requests.delete(id);
          state.finish(Buffer.concat(state.chunks));
          break;
        case '__fetchError':
          throw new Error(message.message);
      }
    } catch (error) {
      requests.delete(id);
      if (type !== '__fetchError') send({ type: '__fetchAbort', id });
      state.reject(error);
      state.fail(error);
    }
  }

  return { request, receive };
}

// A file-backed Blob gives fetch a content length and a replayable body for 307/308
// redirects. Streaming also keeps a large binary or multipart upload off the JS heap.
async function uploadBody(upload, post) {
  const { openAsBlob } = require('node:fs');
  const file = await openAsBlob(upload.file);
  let reported = 0;
  class UploadBody extends Blob {
    stream() {
      let sent = 0;
      let lastUpdate = 0;
      const total = this.size;
      return super.stream().pipeThrough(new TransformStream({
        transform(chunk, controller) {
          sent += chunk.length;
          const now = Date.now();
          if (sent > reported && (sent === total || now - lastUpdate >= 100)) {
            reported = sent;
            lastUpdate = now;
            post({ type: '__fetchUploadProgress', sent, total });
          }
          controller.enqueue(chunk);
        },
      }));
    }
  }
  return new UploadBody(upload.prefix == null ? [file] : [upload.prefix, file, upload.suffix]);
}

function createFetchSupervisor(send) {
  const requests = new Map();

  async function run(message) {
    const { id, incrementalFile, upload } = message;
    const controller = new AbortController();
    const state = { controller };
    requests.set(id, state);
    const post = (event) => send({ id, ...event });
    try {
      const response = await fetch(message.url, {
        method: message.method, headers: message.headers, redirect: message.redirect || 'follow',
        body: upload ? await uploadBody(upload, post) : message.body || undefined, signal: controller.signal,
      });
      post({ type: '__fetchHead', status: response.status, statusText: response.statusText, url: response.url, redirected: response.redirected, headers: [...response.headers] });
      if (response.body) {
        for await (const chunk of response.body) {
          if (!incrementalFile) post({ type: '__fetchChunk', data: chunk });
          else {
            await new Promise((resolve) => {
              state.next = resolve;
              post({ type: '__fetchChunk', data: chunk });
            });
            controller.signal.throwIfAborted();
          }
        }
      }
      post({ type: '__fetchEnd' });
    } catch (error) {
      post({ type: '__fetchError', message: String(error?.cause?.message || error?.message || error) });
    } finally {
      requests.delete(id);
    }
  }

  function abort(state) {
    state.controller.abort();
    state.next?.();
  }

  return {
    receive(message) {
      const state = requests.get(message.id);
      switch (message.type) {
        case '__fetch': void run(message); return true;
        case '__fetchAbort': if (state) abort(state); return true;
        case '__fetchNext': state?.next?.(); return true;
        default: return false;
      }
    },
    close() {
      for (const state of requests.values()) abort(state);
      requests.clear();
    },
  };
}

module.exports = { createFetch, createFetchSupervisor };
