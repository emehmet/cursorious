// Starts everything. Decides nothing: what may be done is decided by the
// application, and this carries it out.
import * as act from './act.js';
import { askOnce, follow } from './consent.js';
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
  show: ({ tab }) => windows.show(tab),
  read,
  hide,
  shot,
  go: ({ tab, url, stop }) => tabs.go(tab, url, stop),
  close: ({ tab, stop }) => tabs.close(tab, stop),
  held: ({ hold, allow }) => tabs.decide(hold, allow === true),
  dialog: ({ tab, dialog, accept }) => tabs.answer(tab, dialog, accept === true),
  stop: () => tabs.releaseAll(),
  aim: act.aim,
  named: act.named,
  press: act.press,
  click: act.click,
  insert: act.insert,
  key: act.key,
  set: act.set,
  wanted: act.wanted,
  give: act.give,
  scroll: act.scroll,
};

const handle = {
  begun: () => tabs.cleanUp(),
  opened: () => windows.tellShown(),
  closed: () => tabs.releaseAll(),
  again: () => start(),
  run(command) {
    if (!Object.hasOwn(commands, command.cmd)) throw new Error(`Unknown command: ${command.cmd}`);
    tabs.tellEarlier(command.tab);
    return commands[command.cmd](command);
  },
};

// The listeners are what makes Chrome start this file, which connects anyway if it may.
const start = () => follow(handle);
// After an update of the folder Chrome tells only of its own start, and that may be
// before there is a window for the question.
for (const event of [chrome.runtime.onInstalled, chrome.runtime.onStartup, chrome.windows.onCreated]) {
  event.addListener(() => {
    askOnce();
    start();
  });
}
chrome.alarms.onAlarm.addListener(start);
chrome.storage.onChanged.addListener(({ agreed }) => {
  start();
  // Also what an earlier service worker has left attached.
  if (agreed?.oldValue === true) tabs.cleanUp();
});
start();
