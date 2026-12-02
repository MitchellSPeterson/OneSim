import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { randomUUID } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import createFileSystem from './filesystem.js';
import print from './print.js';

function fixture(t) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'onesim-print-'));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const files = createFileSystem({ cfg: { dataDir: dir }, expo: { SharedObject: class {} } });
  const requests = [], panels = [], choices = [];
  const base64 = Buffer.from('%PDF-1.7\nfixture').toString('base64');
  const rt = { async request(method, p) { assert.equal(method, 'print.pdf'); requests.push(p); return { base64, numberOfPages: 2 }; } };
  const h = { node: { randomUUID }, nfetch: async url => ({ status: url.endsWith('ok') ? 200 : 404, done: Buffer.from('pdf') }),
    readUri: async uri => assert.match(uri, /^data:/) };
  const { entries, simulators } = print(rt, h, { files, coded: (code, message) => Object.assign(new Error(message), {code}),
    panel: async (title, msg, labels) => { panels.push({title, msg, labels}); return choices.shift() ?? 'Cancel'; } });
  return { api: entries[0].methods, simulate: simulators.print, requests, panels, choices, files, base64, dir, rt };
}

test('paper geometry, naming, optional base64, renderer and write errors', async t => {
  const f = fixture(t);
  const r = await f.api.printToFileAsync({ width: 100, height: 200, orientation: 'landscape', margins: { left: 2, bottom: 3 }, base64: true, useMarkupFormatter: true });
  assert.deepEqual(f.requests[0], { html: '', pageSize: { width: 200, height: 100 }, printableRect: { x: 2, y: 0, width: 198, height: 97 }, useMarkupFormatter: true });
  assert.match(r.uri, /Caches\/Print\/[A-F0-9-]+\.pdf$/);
  assert.equal(r.numberOfPages, 2);
  assert.equal(fs.readFileSync(fileURLToPath(r.uri)).toString('base64'), r.base64);
  const second = await f.api.printToFileAsync(null);
  assert.notEqual(r.uri, second.uri);
  assert.equal('base64' in second, false);
  assert.deepEqual(f.requests[1].pageSize, { width: 612, height: 792 });
  await assert.rejects(f.api.printToFileAsync({format:'pdf'}), {code:'ERR_UNSUPPORTED_FORMAT'});
  fs.rmSync(path.join(f.dir, 'Caches/Print'), { recursive: true });
  fs.symlinkSync(os.tmpdir(), path.join(f.dir, 'Caches/Print'));
  await assert.rejects(f.api.printToFileAsync(), {code:'ERR_PDF_SAVING'});
  f.rt.request = async () => { throw new Error('invalid printable area'); };
  await assert.rejects(f.api.printToFileAsync({margins:{left:900}}), {code:'ERR_PDF_NOT_RENDERED'});
});

test('remote, data and sandbox URIs, direct print results and picker cancellation', async t => {
  const f = fixture(t);
  const printer = {name:'Test printer',url:'ipp://example.test'};
  f.simulate({printers:[printer],result:'completed'});
  await f.api.print({uri:'https://example.test/ok',printerUrl:printer.url});
  await f.api.print({uri:'data:application/pdf;base64,JVBERg=='});
  const file = await f.api.printToFileAsync();
  await f.api.print({uri:file.uri});
  await f.api.print({uri:fileURLToPath(file.uri)});
  for (const uri of ['file:///etc/passwd', '/etc/passwd', 'gopher://example.test/', file.uri+'.missing', 'https://example.test/missing']) {
    await assert.rejects(f.api.print({uri}), {code:'ERR_INVALID_URL'});
  }
  await assert.rejects(f.api.print({html:'text',printerUrl:'unknown'}), {code:'ERR_PRINTING_JOB_FAILED'});
  await assert.rejects(f.api.print({}), {code:'ERR_NO_PRINT_DATA'});
  await assert.rejects(f.api.selectPrinter(), {code:'ERR_PICKER_CANCELED'});
  f.choices.push(printer.name);
  assert.deepEqual(await f.api.selectPrinter(),printer);
  for (const [result,code] of [['cancelled','ERR_PRINT_INCOMPLETE'],['failed','ERR_PRINTING_JOB_FAILED']]) {
    f.simulate({result});
    await assert.rejects(f.api.print({markupFormatterIOS:'old html'}), {code});
    assert.equal(f.requests.at(-1).html,'old html');
  }
});

test('options sheet allows picking a printer, cancellation and single-flight', async t => {
  const f = fixture(t);
  const job = f.api.print({html:'abc'});
  await assert.rejects(f.api.print({html:'abc'}), /already in progress/);
  await assert.rejects(job, {code:'ERR_PRINT_INCOMPLETE'});
  f.simulate({printers:[{name:'Desk',url:'ipp:1'}]});
  f.choices.push('Select Printer','Cancel','Select Printer','Desk','Print');
  await f.api.print({html:'abc'});
  assert.equal(f.panels.at(-1).msg,'Desk');
});
