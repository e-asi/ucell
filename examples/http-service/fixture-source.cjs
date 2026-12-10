const assert = require('node:assert/strict');

// A reference-service edit should fail at fixture generation if its anchor moves.
function replaceOnce(source, anchor, replacement) {
  const at = source.indexOf(anchor);
  assert(at >= 0 && source.indexOf(anchor, at + anchor.length) < 0, 'expected one fixture anchor: ' + anchor);
  return source.slice(0, at) + replacement + source.slice(at + anchor.length);
}

module.exports = { replaceOnce };
