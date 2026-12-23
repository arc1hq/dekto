#!/usr/bin/env node
// Written in ES5 and CommonJS, without `node:` imports, so that every Node parses it and
// prints why it cannot go on instead of a syntax error. The work is in ../src/create.mjs,
// which only Node 24 or newer reaches (require() of an ES module).

var MINIMUM_NODE = 24;
var major = Number(process.versions.node.split(".")[0]);

// Built apart and written with one argument: Biome puts a comma after the last argument of
// a call that spans lines, which Node parses only from version 8.
var tooOld =
  "create-dekto: Dekto needs Node " +
  MINIMUM_NODE +
  " or newer, and this is Node " +
  process.versions.node +
  ". Install Node " +
  MINIMUM_NODE +
  " and run the command again.\n";

if (major < MINIMUM_NODE) {
  process.stderr.write(tooOld);
  process.exitCode = 1;
} else {
  require("../src/create.mjs").main(process.argv.slice(2)).then(exitWith);
}

// A declaration, not a callback: Biome would turn a function expression into an arrow.
/** @param {number} code */
function exitWith(code) {
  process.exitCode = code;
}
