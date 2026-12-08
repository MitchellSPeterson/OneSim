// `.svg` files import as components (react-native-svg-transformer); `.xml` files are assets SvgUri loads from Metro.
const { getDefaultConfig } = require('expo/metro-config');

const config = getDefaultConfig(__dirname);
config.transformer.babelTransformerPath = require.resolve('react-native-svg-transformer/expo');
config.resolver.assetExts = [...config.resolver.assetExts.filter((ext) => ext !== 'svg'), 'xml'];
config.resolver.sourceExts = [...config.resolver.sourceExts, 'svg'];
module.exports = config;
