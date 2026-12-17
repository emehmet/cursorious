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

## Watch it, or do something else

Work begins in front, so you see what the agent does. While you watch, every
window it goes to comes to the front as well. A small button shows that it is
working.

Go to another window at any time, also in the middle of a call. The agent then
goes on behind it and nothing comes forward. This includes another window of the
same application: if the agent works in one document and you write in a second
one, it stays with its own.

The button stays on the screen until the work is done:

- **Click it** to go to the window the agent is using at that moment.
- **Drag it** to wherever it does not bother you. It remembers the place.
- **The red part stops** the agent, like pressing Esc twice.
- If a step needs the front, the button turns orange and waits up to 30 seconds
  for you. Once you come, the work goes on with that step. Otherwise the step is
  not done and the agent is told so.

The agent can say which call is its last, and the button goes away at once.
Otherwise it goes after 12 seconds without a call, and comes back if the agent
was only thinking. If you have left, calls within the next two minutes still stay
behind your window. After that, new work begins in front again.

**The windows the agent works in are locked for you** as long as the button shows.
What you click, scroll or type there would end up among its steps, so it reaches
nothing, and the button says who is working. If the agent uses three windows, all
three are locked. Everything else stays yours: other windows, also of the same
application, the menu bar, the Dock, Command-Tab and the button. A click on a
locked window behind others only brings it forward. Password fields take your
keys, as the agent never fills them. Esc twice or the red part of the button
unlocks everything at once, and so does the end of the work.

The lock is an event listener of Cursorious that looks at clicks and key presses
and keeps nothing. It exists only while the agent works. If Cursorious ends in any
way, macOS removes it.

## Works behind your window

If you are in another window, Cursorious leaves the application where it is. Fields are
filled, items chosen and buttons pressed in the background: your pointer does
not move, your keyboard focus stays where it is and your clipboard is not
touched. An application may still raise itself. Then your window is put back on
top at once, and if the keyboard was taken too, the focus returns within a
fraction of a second, unless you went there yourself.

macOS lets an application come forward with a dialog when your pointer happens
to rest over one of its windows. So while a step may open a dialog, Cursorious
puts a small clear window, 24 points wide, under your pointer. That is usually
very short, and at most about 1.5 seconds if the application does not answer. A
click of yours in exactly that spot and moment is lost.

Some things have limits there, and the agent is told so:

- **Drag and drop** works while both points are visible on the screen. macOS
  drops on the topmost window at that point, so nothing may cover it. While an
  item is dragged, Cursorious listens for the notice that the keyboard was taken
  from your application, and gives it back. It does not see what you type.
- **Free strokes in web pages**, also in Electron applications, need the front. A
  page in the background sees only where a drag begins and ends. A stroke with
  more than two points asks you to come. After one with two points the agent is
  told to check the result. Forms, lists and drag and drop work there.
- **Hovering** needs the real pointer and the window in front, so it asks you to
  come.
- **Two windows of one application** share its keyboard. If you are in one of
  them, the agent can press controls and fill fields by name in the other, but it
  does not type, click a point, scroll or use the menu bar there.
- **LibreOffice** ignores the pointer in the background. Clicking a point,
  dragging and scrolling ask you to come. Cells, sheets and menus still work there
  by name, because Cursorious uses the keyboard for them.
- **Pinta** ignores all background input, so clicking, drawing and typing ask you
  to come.
- **Any other application** may ignore the pointer there too, and macOS does not
  tell. Cursorious looks at what the window describes after a background click,
  drag or scroll. If scrolling changed nothing in either direction, it asks you to
  come. A click is never repeated on its own, as it may have done something that
  does not show. The agent is told and can send it again with `"front": true`.
  Once the same step works in front, Cursorious remembers the application and asks
  right away, until it quits. Windows that describe nothing cannot be judged this
  way.

A page of a browser or an Electron application that other windows cover completely
sleeps: it describes nothing and takes no keys. Its window then moves for a
moment to a free spot of the screen and goes back, without changing the order of
the windows. If there is no free spot, as next to a full-screen application, the
agent is told to ask you to let a part of the window show.

In a run of three minutes, an Electron form was filled and an entry chosen in 43
rounds while the user switched between two other applications. All 43 were
right, the window was fully covered each time and never came to the front.

### See where it works

A frame marks the window the agent is using, and a second pointer with the name
of the agent glides to what it presses. Both are only a drawing: they take no
clicks and no keyboard, and your own pointer stays where it is. The drawing
stands directly above its window, so a window of yours that covers it covers the
drawing too. It disappears about four seconds after the last call, or at once
when you press Esc twice. "Show its window and pointer" in the menu turns it off.

In front, some steps need the real pointer, such as a click at a point or a drag.
The pointer of the agent shows there as well, and yours goes back to where it was
right after the step, unless you are moving it.

No step waits for the drawing. Filling a form took 663 ms without it and 666 ms
with it, two clicks 755 and 742 ms (medians of six).

## How reliable

We ran tasks of
[Cua Driver Bench](https://github.com/trycua/cua/tree/main/libs/cua-driver-bench)
with its own test app, prompts, checkers and witness, and Claude Sonnet 5.5 as
the model. In the background test a simulated user types in another window, and
a run only passes if that user is not disturbed in any of eight ways. We used a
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

With the window in front, versions 0.3 and 0.4 also finished these tasks and two
more, a button that only appears on hover (MB-10) and a tooltip (MB-11), once
each. Those two are not possible in the background. The witness looks 20 times a
second, so a short flicker of a window can go unnoticed. The numbers are from
versions that were tuned on these tasks.

[Published results](https://huggingface.co/datasets/earakely-scale/CuaDriverBench-AgentEnv)
of other tools come from other machines.

### Tasks across several applications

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
- **CDB-G03 is not solved.** The best run got everything right except the sheet.
  GnuCash tells other programs nothing about its windows, so the agent works from
  recognized text and needs many turns.
- The tool was changed between the runs after looking at what went wrong, and in
  the first three our runner had placed some windows wrongly. The last fix,
  scrolling a hidden list row into view, came after the last run and was checked
  without a model only.

### Outside the benchmark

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

**`do`** runs up to 60 steps in order, then returns what `look` returns. It
stops at the first problem and says which step failed. If the window shows the
same as before, the answer says so under `unchanged`. A control or text that has
been scrolled out of view is scrolled into view first. With `"open": true` it
starts the application first, behind your window, if it is not running or has no
window. Only installed applications can be started, not one in a download folder.

When an application has several windows, the answer lists their titles under
`windows`. Both tools take `"window": "notes.txt"` to work with one of them. Text
and keys go to that window only. A click is refused where another window of the
same application covers the point; pressing by name still works there.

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
- Background input uses functions that Apple does not document. A macOS update
  can break them; Cursorious then refuses instead of disturbing you.
- Only tested on one Mac so far. Windows and Linux are not supported.

## Development

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

| File | Purpose |
|---|---|
| `src/ax.rs` | Reads windows and presses controls through Accessibility |
| `src/background.rs` | Input for a window behind the user's own |
| `src/show.rs` | The frame and the pointer of the agent |
| `src/watch.rs` | Whether the user is watching, and the button for when they are not |
| `src/cover.rs` | Keeps an application in the background when it opens a dialog |
| `src/shield.rs` | Keeps the user's input out of the windows the agent works in |
| `src/focus_guard.rs` | Gives the keyboard back during a background drag |
| `src/hands.rs` | Runs the steps of a call |
| `src/launch.rs` | Starts an application in the background |
| `src/image.rs` | Optional window pictures and the text in them |
| `src/mouse.rs` | Pointer events |
| `src/notes.rs` | The user's notes for single applications |
| `src/policy.rs` | Blocked applications and risky steps |
| `src/consent.rs` | The approval dialog |
| `src/stop.rs` | Double Esc |
| `src/server.rs` | MCP, the socket and the stdio bridge |

## License

[MIT](LICENSE). Parts are derived from OpenDive, copyright its contributors, and
the way background input is delivered follows
[Cua Driver](https://github.com/trycua/cua/tree/main/libs/cua-driver), copyright
Cua AI, Inc. Both are also under MIT.

Cursorious is an independent project. It is not affiliated with OpenDive, Cua, the
Cursor editor, Anthropic, Apple or any film.
