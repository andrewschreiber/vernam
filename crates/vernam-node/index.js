'use strict';
// Loads the addon for this platform: vernam_node.<platform>-<arch>.node next to this file
// (scripts/build.sh puts it there). Electron: unpack *.node from the asar.
const path = require('node:path');

const file = `vernam_node.${process.platform}-${process.arch}.node`;
module.exports = require(path.join(__dirname, file));
