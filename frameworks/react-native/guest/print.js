'use strict';

const { pathToFileURL } = require('node:url');

module.exports = function print(rt, h, { panel, coded, files }) {
  let printers = [], result, printing = false;
  const incomplete = () => coded('ERR_PRINT_INCOMPLETE', 'Printing did not complete');
  const failed = reason => coded('ERR_PRINTING_JOB_FAILED', "Printing job encountered an error: '" + reason + "'");

  async function render(options, html) {
    let { width = 612, height = 792 } = options;
    if (options.orientation === 'landscape' && height > width) [width, height] = [height, width];
    const { left = 0, right = 0, top = 0, bottom = 0 } = options.margins ?? {};
    const printableRect = { x: left, y: top, width: width - left - right, height: height - top - bottom };
    try {
      return await rt.request('print.pdf', { html, pageSize: { width, height }, printableRect, useMarkupFormatter: !!options.useMarkupFormatter });
    } catch (error) {
      throw coded('ERR_PDF_NOT_RENDERED', "Error occurred while printing to PDF: '" + error.message + "'");
    }
  }
  async function checkUri(uri) {
    try {
      if (/^https?:\/\//i.test(uri)) {
        const response = await h.nfetch(uri, {});
        await response.done;
        if (response.status !== 200) throw new Error();
      } else if (/^data:/i.test(uri)) {
        await h.readUri(uri);
      } else {
        await files.legacy.readAsStringAsync(uri.startsWith('/') ? pathToFileURL(uri).href : uri, { encoding: 'base64', length: 1 });
      }
    } catch {
      throw coded('ERR_INVALID_URL', 'The specified url is not valid for printing');
    }
  }
  async function selectPrinter() {
    const labels = printers.map(p => printers.some(q => q !== p && q.name === p.name) || p.name === 'Cancel' ? p.name + ' (' + p.url + ')' : p.name);
    const options = printers.slice();
    const selection = await panel('Select Printer', options.length ? '' : 'No Printers Found', [...labels, 'Cancel']);
    const printer = options[labels.indexOf(selection)];
    if (!printer) throw coded('ERR_PICKER_CANCELED', 'Printer picker has been cancelled');
    return { ...printer };
  }
  const methods = {
    selectPrinter,
    async printToFileAsync(options) {
      options ??= {};
      if (options.format === 'pdf') throw coded('ERR_UNSUPPORTED_FORMAT', "Given format 'pdf' is not supported");
      const { base64, numberOfPages } = await render(options, options.html ?? '');
      const dir = files.legacyConstants.cacheDirectory + 'Print/';
      const uri = dir + h.node.randomUUID().toUpperCase() + '.pdf';
      try {
        await files.legacy.makeDirectoryAsync(dir, { intermediates: true });
        await files.legacy.writeAsStringAsync(uri, base64, { encoding: 'base64' });
      } catch { throw coded('ERR_PDF_SAVING', 'Error occurred while saving the PDF'); }
      return { uri, numberOfPages, ...(options.base64 && { base64 }) };
    },
    async print(options = {}) {
      if (printing) throw new Error('Another print request is already in progress');
      printing = true;
      try {
        const html = options.markupFormatterIOS ?? options.html;
        if (options.uri != null) await checkUri(options.uri);
        else if (html != null) await render(options, html);
        else throw coded('ERR_NO_PRINT_DATA', 'No data to print. You must specify `uri` or `html` option');
        if (options.printerUrl) {
          if (!printers.some(p => p.url === options.printerUrl)) throw failed('Provided printer is not available.');
        } else if (!result) {
          let printer;
          for (;;) {
            const choice = await panel('Print Options', printer?.name ?? 'No Printer Selected', ['Select Printer', ...(printer ? ['Print'] : []), 'Cancel']);
            if (choice === 'Print' && printer) break;
            if (choice !== 'Select Printer') throw incomplete();
            try { printer = await selectPrinter(); }
            catch (e) { if (e.code !== 'ERR_PICKER_CANCELED') throw e; }
          }
        }
        if (result === 'failed') throw failed('unknown error');
        if (result === 'cancelled') throw incomplete();
      } finally { printing = false; }
    },
  };
  return {
    entries: [{ name: 'ExpoPrint', package: 'expo-print', kind: 'expo', status: 'implemented',
      constants: { Orientation: { portrait: 'portrait', landscape: 'landscape' } }, methods }],
    simulators: { print(state) {
      if (Array.isArray(state.printers)) printers = state.printers.map(({ name, url }) => ({ name, url }));
      if ('result' in state) result = state.result;
    } },
  };
};
