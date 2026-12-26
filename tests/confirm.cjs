// Exercise the actual WebView script against a minimal YouTube Music menu.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const test = require("node:test");
const script = fs.readFileSync("src/bin/confirm.js", "utf8");
function fixture() {
  const config = {LOGGED_IN: true, SESSION_INDEX: "2", DATASYNC_ID: "123||"};
  const window = {ytcfg: {get: key => config[key]}};
  const header = {getClientRects: () => [1], innerText: "Music\n@my-channel"};
  const location = {origin: "https://music.youtube.com"};
  let button;
  const document = {
    getElementById: () => button, createElement: () => ({style: {}}),
    querySelectorAll: () => [header], querySelector: () => null,
    body: {append: child => { button = child; }},
  };
  const run = () => vm.runInNewContext(script, {location, document, window, top: window, LABELS: ["Open", "Confirm"]});
  const click = (isTrusted = true) => button.onclick({isTrusted, stopPropagation() {}});
  return {config, header, location, run, click};
}
test("no automatic sign-in and no synthetic confirmation", () => {
  const f = fixture();
  assert.equal(f.run(), undefined);
  f.click(false);
  assert.equal(f.run(), undefined);
  f.click();
  assert.deepEqual({...f.run()}, {handle: "@my-channel", id: "123", index: "2", page: ""});
});
test("a new channel requires a new click and gets its own page ID", () => {
  const f = fixture();
  f.run();
  f.click();
  f.config.DATASYNC_ID = "456||123";
  f.header.innerText = "Brand\n@brand";
  assert.equal(f.run(), undefined);
  f.click();
  assert.deepEqual({...f.run()}, {handle: "@brand", id: "456", index: "2", page: "456"});
  f.config.DELEGATED_SESSION_ID = "789";
  assert.equal(f.run(), undefined);
});
test("no confirmation on a foreign origin, logged out, or without an active handle", () => {
  const f = fixture();
  f.location.origin += ".example";
  assert.equal(f.run(), undefined);
  f.location.origin = "https://music.youtube.com";
  f.config.LOGGED_IN = false;
  assert.equal(f.run(), undefined);
  f.config.LOGGED_IN = true;
  f.header.innerText = "Music";
  f.run();
  f.click();
  assert.equal(f.run(), undefined);
});
