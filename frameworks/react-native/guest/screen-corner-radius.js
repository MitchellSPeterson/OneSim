// expo-screen-corner-radius (native module `ExpoScreenCornerRadius`): the display's corner radius from the session's
// device profile (`SIMCORE_CORNER_RADIUS`, the value the host's phone frame rounds the screen with).
//   iOS: the module looks the model up in BezelKit's table and returns points as stored (e.g. 47.33); a home-button
//        phone is in the table with 0, so it returns zeros, not null. An unknown model returns null.
//   Android: WindowInsets.getRoundedCorner(...).radius is whole pixels; the module converts to dp rounded to two
//        decimals. A display without rounded corners reports no corner at all, so every function returns null.
// Every simulated profile has one radius on all four corners, so rotation does not move them.
'use strict';

// `radius`: points/dp from the profile, or null when the host did not say (unknown device -> null, as on hardware).
module.exports = function screenCornerRadius({ android, radius, scale }) {
  const known = typeof radius === 'number' && Number.isFinite(radius) && radius >= 0;
  const value = !known ? null
    : android ? (radius > 0 && scale > 0 ? pxToDp(Math.round(radius * scale), scale) : null)
      : radius;
  const radii = () => (value == null ? null : { topLeft: value, topRight: value, bottomLeft: value, bottomRight: value });
  const largest = () => { const r = radii(); return r && Math.max(r.topLeft, r.topRight, r.bottomLeft, r.bottomRight); };
  return {
    getCornerRadiusSync: largest,
    getCornerRadius: async () => largest(),
    getCornerRadiiSync: radii,
    getCornerRadii: async () => radii(),
  };
};

// CornerRadiiCalculator.pxToDp: px / density, rounded to two decimals.
function pxToDp(px, density) {
  return Math.round(px / density * 100) / 100;
}
module.exports.pxToDp = pxToDp;
