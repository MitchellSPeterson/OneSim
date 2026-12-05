'use strict';

// Slider ranges are in source pixels. All preview changes reuse the source bitmap. Only
// confirmation encodes bytes, so quick drags cannot leave an older encode on screen.
module.exports = function editSquare(rt, asset, nextId, finish, cover) {
  const { width, height } = asset;
  const maximum = Math.min(width, height);
  if (!Number.isInteger(maximum) || maximum < 1) throw new Error('Cannot crop an image without pixel dimensions');
  let side = maximum;
  let cx = width / 2, cy = height / 2;
  const clamp = (n, max) => Math.max(0, Math.min(max, n));
  const rectangle = () => ({ x: clamp(Math.floor(cx - side / 2), width - side), y: clamp(Math.floor(cy - side / 2), height - side), side });
  const fields = { zoom: nextId(), x: nextId(), y: nextId() };
  const use = nextId(), cancel = nextId();
  const inputs = new Map(), run = new Map();
  const entry = { kind: 'imagePicker', inputs, run, layer: cover ? { kind: 'cover' } : { kind: 'sheet', dismiss: cancel, dragIndicator: true } };

  function text(id, value, style) {
    return { kind: 'text', id, text: value, modifiers: [{ font: { style } }] };
  }
  function control(key, label, value, maximum, minimum = 0) {
    const id = 'crop-' + key;
    return { kind: 'vstack', id: id + '-group', spacing: 3, children: [
      text(id + '-label', label, 'subheadline'),
      { kind: 'slider', id, label, value, min: minimum, max: maximum, step: 1, field: fields[key], disabled: minimum === maximum },
    ] };
  }
  function button(id, label, action) {
    return { kind: 'button', id, action, label: text(id + '-label', label, 'body') };
  }
  function draw() {
    const crop = rectangle();
    const children = [
      text('crop-title', 'Square crop', 'title2'),
      { kind: 'image', id: 'crop-preview', bitmap: { path: asset.file, width, height, scale: 1, crop }, resizable: true,
        contentMode: 'fit', ...(side < 220 && { interpolation: 'none' }), modifiers: [{ frame: { width: 220, height: 220 } }] },
      text('crop-size', side + ' × ' + side + ' px', 'caption'),
      control('zoom', 'Zoom', maximum - side + 1, maximum, 1),
      control('x', 'Horizontal position', crop.x, width - side),
      control('y', 'Vertical position', crop.y, height - side),
      { kind: 'hstack', id: 'crop-actions', spacing: 24, children: [button('crop-cancel', 'Cancel', cancel), button('crop-use', 'Use square crop', use)] },
    ];
    entry.layer.content = { kind: 'scroll', id: 'crop-scroll', axis: 'vertical', child: {
      kind: 'vstack', id: 'crop-editor', spacing: 10, children, modifiers: [{ padding: { top: 18, bottom: 18, leading: 20, trailing: 20 } }],
    } };
    rt.scheduleEmit();
  }
  for (const [key, field] of Object.entries(fields)) {
    inputs.set(field, raw => {
      if (typeof raw !== 'string' || !raw.trim() || !Number.isFinite(Number(raw))) return;
      const value = Math.round(Number(raw));
      if (key === 'zoom') side = maximum - clamp(value - 1, maximum - 1);
      else if (key === 'x') cx = clamp(value, width - side) + side / 2;
      else cy = clamp(value, height - side) + side / 2;
      draw();
    });
  }
  return new Promise((resolve, reject) => {
    run.set(cancel, () => resolve({ canceled: true, assets: null }));
    run.set(use, () => finish(rectangle()).then(asset => resolve({ canceled: false, assets: [asset] }), reject));
    rt.alerts.push(entry);
    draw();
  });
};
