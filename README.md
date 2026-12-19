# Cursorious

**Fast & Cursorious: quick hands for AI agents on macOS.**

Cursorious is a small menu bar app that lets an AI agent, such as Claude Code,
use your Mac applications through [MCP](https://modelcontextprotocol.io). It
reads a window as text through macOS Accessibility and runs many steps in one
call, so the agent does not need a screenshot between every click.

It contains no AI model and needs no API key. Your agent does the thinking.

> Cursorious grew out of [OpenDive](https://github.com/hasanyahsitr/opendive) by
> Hasan Yahşi, a desktop assistant with its own model, voice and interface. The
> window reading, the approval rules and the idea of acting by control name
> come from there. Thank you!

## How fast

Measured with version 0.1.0 on one Apple silicon Mac with macOS 27. These are the times of the
tool calls themselves, without the time your agent needs to think.

| Task | Calls | Time |
|---|---|---|
| Press 7 Calculator keys and read the result | 1 | about 0.2 s |
| Draw a clock with 12 numbers in Pinta | 1 | 1.8 s |

## The screen is the agent's while it works

While the agent works, the whole screen is reserved for it. A sign at the bottom
says so. Your clicks and keys reach no application, so nothing of yours ends up
among its steps, and a click brings a warning. **Press Esc twice or click Stop** to
end it at once. This also withdraws all approvals.

The screen stays reserved between two calls, while the agent thinks. It is yours
again as soon as the agent says that a call is its last, when Cursorious asks you
something, and otherwise eight seconds after the last call. The window for forcing
an application to quit still opens with Command, Option and Escape. Cursorious
holds your input back itself and keeps none of it, so if it quits, macOS gives the
input back.

The agent has a pointer of its own, and yours stays free to reach the Stop button.
In applications of Apple, Chromium browsers, Electron applications and Pinta, clicks
and scrolling go right to the window. Everywhere else they need the real pointer,
because some applications, LibreOffice among them, would take such a click for one
at the place where your pointer is. Dragging, hovering and opening a menu button at
a point always need it. A step borrows the pointer then and puts it back. You do
not see that: the real pointer is hidden meanwhile, and a drawing of yours stays
where it is and follows your hand. Only hovering shows it for a moment as it
arrives, because applications show no tooltip for a pointer that comes hidden.

Up to version 0.14 the agent could also work behind your window. That is gone.
`look` still reads a window without bringing it forward.

### See where it works

A frame marks the window the agent is using, and a second pointer with the name
of the agent glides to what it presses. Both are only a drawing: they take no
clicks and no keyboard. The drawing disappears about four seconds after the last call, or at once
when you press Esc twice. "Show its window and pointer" in the menu turns it off.

No step waits for the drawing. Filling a form took 663 ms without it and 666 ms
with it, two clicks 755 and 742 ms (medians of six).

## How reliable

We ran tasks of
[Cua Driver Bench](https://github.com/trycua/cua/tree/main/libs/cua-driver-bench)
with its own test app, prompts, checkers and witness, and Claude Sonnet 5.5 as
the model.

The benchmark has 15 tasks. Ten of them have published results on a Mac, from any
tool, and those are the ten we ran, five times each, with the window in front and
the screen reserved. Each cell shows how many runs passed and the median time in
seconds. 🏆 and bold italics mark the best in a row.

| Task | Cursorious 0.15.10 and 0.15.12 | aside 1.26 | cua-driver 0.76.3 | cua-driver 0.47.10 | agent-desktop 1.2.0 | macos-harness 0.2.1 | codex-computer-use |
|---|---|---|---|---|---|---|---|
| Two-step form with a permission prompt (IR-01) | 🏆 ***5/5, 10 s*** | 5/5, 13 s | 5/5, 19 s | 5/5, 16 s | 5/5, 20 s | 5/5, 18 s | 5/5, 20 s |
| Reorder form with a notification (IR-02) | 🏆 ***5/5, 9 s*** | 5/5, 12 s | 5/5, 12 s | 🏆 ***5/5, 9 s*** | 5/5, 21 s | 5/5, 13 s | 5/5, 15 s |
| Two edits with "save changes?" prompts (IR-03) | 🏆 ***5/5, 12 s*** | 5/5, 18 s | 5/5, 18 s | 5/5, 21 s | 5/5, 23 s | 5/5, 20 s | 5/5, 20 s |
| Web sign-up with a cookie banner (IR-04) | 🏆 ***5/5, 12 s*** | 5/5, 13 s | 5/5, 14 s | 5/5, 22 s | 5/5, 21 s | 5/5, 15 s | 4/5, 19 s |
| Reorder a list by dragging (MB-09) | 🏆 ***5/5, 8 s*** | 5/5, 12 s | 5/5, 11 s | 5/5, 20 s | 5/5, 27 s | 5/5, 21 s | 2/5, 218 s |
| A button that only appears on hover (MB-10) | 🏆 ***5/5, 7 s*** | 5/5, 12 s | 5/5, 14 s | 5/5, 15 s | 5/5, 15 s | 0/5 | 0/5 |
| A tooltip (MB-11) | 🏆 ***5/5, 15 s*** | 5/5, 17 s | 5/5, 29 s | 5/5, 40 s | 5/5, 87 s | 0/5 | 0/5 |
| Replan a day from mail, chat, calendar and a sheet (CDB-G02) | 🏆 ***5/5, 34 s*** | 5/5, 88 s | 5/5, 155 s | 3/5, 172 s | 0/5 | 2/5, 221 s | 0/5 |
| Match payments in mail, GnuCash and a sheet (CDB-G03) | 🏆 ***5/5, 134 s*** | 5/5, 139 s | 0/5 | 0/5 | 0/5 | 0/5 | 0/5 |
| Find duplicate reports in a browser and a log (CDB-G04) | 🏆 ***5/5, 32 s*** | 5/5, 66 s | 2/5, 67 s | 5/5, 199 s | 0/5 | 5/5, 113 s | 5/5, 127 s |
| **Runs passed** | 🏆 ***50 of 50*** | 🏆 ***50 of 50*** | 42 of 50 | 43 of 50 | 35 of 50 | 32 of 50 | 26 of 50 |

Nine tasks were run with Cursorious 0.15.10 and CDB-G03 with 0.15.12. The medians
add up to 271 seconds, those of aside to 390. Please read that with care:

- **CDB-G03 took five series to pass five times.** With windows of the benchmark's
  sizes it passed 4 and 3 of 5 with 0.15.10, 4 and 3 of 5 with 0.15.11, and 5 of 5
  with 0.15.12; the table shows the last series. In the lost runs the agent wrote
  its own status words into the sheet, as the allowed ones are on a second sheet
  it did not open (three times, once also changing a protected transaction), wrote
  a wrong vendor name (twice), or gave up in GnuCash (once). 0.15.11 returns the
  other sheets of a workbook with the first step in it. 0.15.12 tells when a
  window opened and closed again within one call: there, GnuCash had asked whether
  to save a changed transaction, the agent's own Return had answered Cancel, and
  the agent took its clicks for lost. In the first 0.15.11 series the other sheets
  came only in the first run, a fault fixed before the second. aside passed all
  five of its runs; with five runs a series, 5 of 5 for both does not show that
  one is more reliable than the other.
- **The windows have the benchmark's sizes, not its places.** The test Mac's screen
  is 1496 by 967 points, smaller than the benchmark's 1920 by 1080, so a window that
  did not fit was moved left or up, never made smaller. Before we did that, GnuCash
  opened narrower and its Reconcile button was cut off the toolbar; aside's agent
  used that button in all five of its runs.
- **The tool was improved between series, after looking at what went wrong.** With
  the narrower windows, 0.15.7 passed 48 of 50 and 0.15.8 45 of 50, and CDB-G03
  alone passed 2 of 5 with 0.15.9 and 3 of 5 with 0.15.10. What failed was fixed
  in general, not for the task: menus in Electron that were pressed before they
  had opened, clicks by position after the rows had moved, a second click on a
  cell that the guard for moved rows refused, and the two changes above. In the
  0.15.8 series text recognition stopped working in an app that had run for hours;
  after a restart it worked again, and the cause is not known.
- **The machines differ**, and we used a small runner of our own with the approval
  questions off and window pictures on. GnuCash showed numbers in the Mac's own
  regional format, not the English one. This is not an official result.
- The other five tasks have no published Mac results, and we did not run them:
  CDB-S02 to CDB-S04 and WEB-01 and WEB-02.

The numbers of the other tools are the
[published results](https://huggingface.co/datasets/earakely-scale/CuaDriverBench-AgentEnv)
of macOS runs in the foreground with the same model, read on December 18, 2026.

### Earlier versions, behind the user's window

**These runs are from versions 0.5 to 0.8, which worked in the background.** In that
test a simulated user types in another window, and a run only passes if that user is not
disturbed in any of eight ways. We used a
small runner of our own, with the approval questions off and window pictures on,
so this is not an official result.

| Task | Done | User undisturbed | Median time |
|---|---|---|---|
| Two-step form with a permission prompt (IR-01) | 3 of 3 | 3 of 3 | 13 s |
| Reorder form with a notification (IR-02) | 3 of 3 | 3 of 3 | 7 s |
| Two edits with "save changes?" prompts (IR-03) | 3 of 3 | 3 of 3 | 18 s |
| Web sign-up with a cookie banner (IR-04) | 3 of 3 | 3 of 3 | 12 s |
| Reorder a list by dragging (MB-09) | 3 of 3 | 3 of 3 | 11 s |

These are background runs. IR-01 and IR-03, the two tasks with dialogs, were run
with version 0.6.1 and with the pointer resting over the test window on purpose.
The other three were run with 0.6.0 and not repeated. Before 0.6.1 an application
came to the front for a moment with every dialog when the pointer was there: 0.6.0
was undisturbed in 0 of 6 runs of those two tasks. The fix was tested for buttons
and list rows pressed by name. Dialogs opened by a key or by a click on a point
use the same method, but have not been tested.

The witness looks 20 times a
second, so a short flicker of a window can go unnoticed. The numbers are from
versions that were tuned on these tasks.

#### Tasks across several applications

The benchmark also has tasks that need three or four applications at once. We
ran three of them in the background, nine runs in all, while building 0.8.1:

| Task | Done | User undisturbed | Time when done |
|---|---|---|---|
| Replan a day from mail, chat, calendar and a sheet (CDB-G02) | 1 of 2 | 2 of 2 | 41 s |
| Match payments in mail, GnuCash and a sheet (CDB-G03) | **0 of 4** | 4 of 4 | |
| Find duplicate reports in a browser and a log (CDB-G04) | 2 of 2 | 0 of 2 | 48 s, 52 s |

- **This is not ahead of the best published result.** With the same model, the
  best tool there passes 12 of 15 background runs of these tasks.
- **CDB-G04 does not count as a pass under the benchmark's rules**, because the
  pointer moved in both runs. In the second run we recorded every pointer event:
  all came from the hardware, none from a program. The first run has no such
  record.
- **CDB-G03 was not solved.** The best run got everything right except the sheet.
  GnuCash tells other programs nothing about its windows, so the agent works from
  recognized text and needs many turns.
- The tool was changed between the runs after looking at what went wrong, and in
  the first three our runner had placed some windows wrongly. The last fix,
  scrolling a hidden list row into view, came after the last run and was checked
  without a model only.

#### Outside the benchmark

We also tried a few things outside the benchmark, in the background, with the
same witness and version 0.5:

| What | Done | User undisturbed |
|---|---|---|
| Drag a file into a folder in Finder | 5 of 5 | 3 of 5 |
| Drag files from Finder into another application | 6 of 6 | 6 of 6 |
| Form, pop-up list, typing and list order in a small Electron page | 12 of 12 | 12 of 12 |
| Free stroke in that Electron page | 0 of 3 | 3 of 3 |

Version 0.7 was tried in the same way: starting Dictionary, asking TextEdit for a
new window, and typing into one of two TextEdit documents. All of it worked and
the user was undisturbed, but each was tried only once or twice.

In the two disturbed Finder runs of version 0.5, Finder came to the front at the moment of the drop and
was sent back within about a tenth of a second. On a very busy Mac a dialog can
flicker more often.

## Tools

**`look`** returns the front window of an application: title, size, displayed
text, control names with their current values, and named areas. With
`"positions": true` it adds where each one is. With `"image": true` it adds a
picture of the window, if you have switched that on. A LibreOffice sheet is
returned row by row (`"A2=GNC-512 | D2=1248.6"`) with the names of the other
sheets, and a web page in Chrome or a related browser with its address. The
titles of the menus are listed too.

**`do`** runs up to 60 steps in order, then returns what `look` returns. The
first `do` in a LibreOffice workbook also returns its other sheets, up to 40
filled rows each, as their rules are often there; the sheet and cell in view are
selected again afterwards. It stops at the first problem and says which step
failed. If the window shows the
same as before, the answer says so under `unchanged`. A control or text that has
been scrolled out of view is scrolled into view first. With `"open": true` it
starts the application first, if it is not running or has no
window. Only installed applications can be started, not one in a download folder.

When an application has several windows, the answer lists their titles under
`windows`. Both tools take `"window": "notes.txt"` to work with one of them. Text
and keys go to that window only.

```json
{
  "app": "Calculator",
  "steps": [{ "press": ["All Clear", "4", "5", "Add", "1", "8", "Equals"] }]
}
```

| Step | Example |
|---|---|
| Press controls or displayed text by name | `{"press": ["Bold", "Save#2"]}` |
| Fill text fields, choose pop-up items, check the result | `{"fill": {"Full name": "Ada", "Seats": "4"}}` |
| Fill cells in LibreOffice | `{"fill": {"B2": "paid", "C2": "12.50"}}` |
| Choose from the menu bar, without opening it | `{"menu": ["File", "Save"]}` |
| List what a menu holds | `{"menu": ["File"]}` |
| Rest the pointer | `{"hover": "Actions"}` `{"hover": [120, 80]}` |
| Click, double-click | `{"click": [120, 80]}` `{"double_click": "notes.txt"}` |
| Reorder a list by name | `{"move": {"item": "Milk", "above": "Bread"}}` |
| Drag one stroke | `{"drag": [[10, 10], [200, 90]]}` |
| Drag to another application | `{"drag_to": {"from": [80, 120], "app": "TextEdit", "to": [200, 150]}}` |
| Type, press a key | `{"type": "hello"}` `{"key": "cmd+z"}` |
| Type around a circle | `{"type_ring": {"center": [300, 300], "radius": 180, "items": ["12", "1"]}}` |
| Scroll | `{"scroll": [200, 200, 5]}` |
| Wait | `{"wait_text": "Done"}` `{"wait_ms": 200}` |

Points are measured from the top-left corner of the window.

## Install

You need macOS, the Xcode command line tools and a recent stable
[Rust](https://rustup.rs). There are no prebuilt downloads yet.

```bash
git clone https://github.com/emehmet/cursorious.git
cd cursorious
scripts/install.sh
```

Then allow **Cursorious** in System Settings > Privacy & Security >
Accessibility. It does not need Screen Recording.

### Optional: window pictures

Some applications do not describe their controls. For those you can switch on
"Allow window pictures" in the menu. macOS then asks for the Screen Recording
permission; restart Cursorious after you allow it. The agent gets a single
picture when it asks for one. It shows the windows of that one application and
nothing else on your screen, and it is not saved to disk. Hiding keys and card
numbers does not work in pictures.

With pictures on, an application that describes nothing at all, such as GnuCash,
can be read as well: Cursorious recognizes the text in its window with Apple's
Vision framework, on your Mac. The agent gets every text with its position and can
press it by name. Small or cut-off text can be misread.

Add it to Claude Code:

```bash
claude mcp add --scope user cursorious -- /Applications/Cursorious.app/Contents/MacOS/cursorious --mcp
```

Other MCP clients can start the same command over stdio.

The script signs the app with a Developer ID or Apple Development certificate
if your keychain has one. Without a certificate the signature changes with
every build, and macOS will ask for the permission again after each one.

### Notes for an application

"Edit app notes…" in the menu opens a text file. Write down once how you want an
application to be used, and the agent reads it whenever it works there:

```text
# Mail
Sign with: Best wishes, Ada. Save as a draft, never send.

# com.apple.TextEdit
Save new documents in the Notes folder.
```

- A heading is the name of the application as the menu bar shows it, or its
  bundle identifier. Changes count at once.
- The agent gets only the note of the application it is using, as `user_notes`:
  with every `look`, and with `do` when it does not have it yet.
- Notes go to your agent, so do not write passwords there. Up to 2000 characters
  each; text that looks like an API key or a card number is hidden.
- A note is advice, not a lock. It does not switch off any question, and the
  agent may still get it wrong.
- The tools cannot change notes, but an agent that can edit files on your Mac can.

No notes were used in the benchmark runs above.

## You stay in control

- **Every application needs your yes** before an agent can read or use it. The
  approval ends when Cursorious quits or you stop it.
- **Risky steps ask every time:** controls and menu items named Delete, Send, Pay
  and similar words in English and Turkish, Quit, Cmd+Q, and Return after typing.
- **Press Esc twice to stop.** The running call ends and all approvals are
  withdrawn. The menu bar icon can do the same.
- **You can switch the questions off** with "Allow everything, don't ask" in the
  menu. It is off by default, an agent has no tool to turn it on, and pressing
  Esc twice turns it off again. The agent can then press delete, send and pay
  buttons without asking you.
- **Some applications are never available,** including common terminals, code
  editors, password managers, System Settings and Cursorious itself.
- **Password fields** are not read, and typing into one is refused.
- **No network port.** The app listens on a Unix socket that only your user
  account can open. There are no shell, file or clipboard tools.

### Limits you should know

- These are safeguards, not a sandbox. Risky controls are recognised by their
  name, so one with an unusual name, an icon without a label or another
  language can be missed. Watch what your agent does.
- What `look` reads goes to your agent, and so usually to its model provider.
  Text that looks like an API key or a card number is hidden, but other private
  text is not. Only allow applications whose content you are willing to share.
- Text in a window can contain instructions written to trick an agent. The
  tools tell the agent to treat it as data, but cannot guarantee that it does.
- Web browsers are not blocked. Think before you allow one.
- Windows on another desktop (Space) are usually not listed.
- Some applications, Pinta among them, do not describe their controls to macOS.
  There the agent needs window pictures.
- The screen has to be unlocked.
- Input that is sent to a window uses functions that Apple does not document. A
  macOS update can break them. The real pointer still works then.
- Only tested on one Mac so far. Windows and Linux are not supported.

## Development

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

| File | Purpose |
|---|---|
| `src/ax.rs` | Reads windows and presses controls through Accessibility |
| `src/cursor.rs` | Hiding the real pointer while a step uses it |
| `src/direct.rs` | Input for one window, without the real pointer |
| `src/show.rs` | The frame and the pointer of the agent |
| `src/lock.rs` | Reserves the screen while the agent works |
| `src/tap.rs` | Holds the user's clicks and keys back |
| `src/hands.rs` | Runs the steps of a call |
| `src/launch.rs` | Starts an application |
| `src/image.rs` | Optional window pictures and the text in them |
| `src/mouse.rs` | Pointer events |
| `src/notes.rs` | The user's notes for single applications |
| `src/policy.rs` | Blocked applications and risky steps |
| `src/consent.rs` | The approval dialog |
| `src/stop.rs` | Double Esc |
| `src/server.rs` | MCP, the socket and the stdio bridge |

## License

[MIT](LICENSE). Parts are derived from OpenDive, copyright its contributors, and
the way input is delivered to a window follows
[Cua Driver](https://github.com/trycua/cua/tree/main/libs/cua-driver), copyright
Cua AI, Inc. Both are also under MIT.

Cursorious is an independent project. It is not affiliated with OpenDive, Cua, the
Cursor editor, Anthropic, Apple or any film.
