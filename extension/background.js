// Starts everything. Decides nothing: what may be done is decided by the
// application, and this carries it out.
import * as act from './act.js';
import { connect } from './link.js';
import { hide, read, shot } from './read.js';
import * as tabs from './tabs.js';
import * as windows from './windows.js';

const commands = {
  tabs: () => windows.list(),
  open: ({ group, stop }) => windows.open(group, stop),
  attach: ({ tab, stop }) => tabs.attach(tab, stop),
  release: ({ tab }) => tabs.release(tab),
  idle: ({ tab }) => tabs.idle(tab),
  activate: ({ tab }) => windows.activate(tab),
  read,
  hide,
  shot,
  go: ({ tab, url, stop }) => tabs.go(tab, url, stop),
  held: ({ hold, allow }) => tabs.decide(hold, allow === true),
  dialog: ({ tab, dialog, accept }) => tabs.answer(tab, dialog, accept === true),
  stop: () => tabs.releaseAll(),
  aim: act.aim,
  named: act.named,
  press: act.press,
  insert: act.insert,
  key: act.key,
  set: act.set,
  scroll: act.scroll,
};

const handle = {
  opened: () => windows.tellShown(),
  closed: () => tabs.releaseAll(),
  run(command) {
    if (!Object.hasOwn(commands, command.cmd)) throw new Error(`Unknown command: ${command.cmd}`);
    tabs.tellEarlier(command.tab);
    return commands[command.cmd](command);
  },
};

// The listeners are what makes Chrome start this file, which connects anyway.
const start = () => connect(handle);
chrome.runtime.onInstalled.addListener(start);
chrome.runtime.onStartup.addListener(start);
chrome.alarms.onAlarm.addListener(start);
start();
