# Cursorious

**Fast & Cursorious: quick hands for AI agents on macOS.**

[Türkçe](README.tr.md)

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

## It works behind your window

The agent works in one window, and that window stays where it is, also when others
cover it completely. Clicks, scrolling and keys go right to it. Your own window stays
in front, and your pointer and keyboard stay with you.

**Only the window of the agent is kept from you while it works.** What you click,
scroll or type there reaches nothing, so nothing of yours ends up among its steps, and
a click brings a warning. Dialogs that its steps open belong to it as well. If a window
opens just when both you and the agent have done something, it stays yours, and the
agent stops until it has said which window it means. Everything else is yours: other
applications, other windows of the same one, the Dock and the menu bar.

A sign in the corner says where the agent is working. **Click the sign, or the window
itself, to watch:** the window comes to the front and the agent goes on. That click
presses nothing in the window. **Press Esc twice or click Stop** to end the work at
once and have the window back. This also withdraws all approvals.

The window stays reserved between two calls, while the agent thinks. It is yours again
as soon as the agent says that a call is its last, when Cursorious asks you something,
and otherwise eight seconds after the last call. Cursorious holds your input back
itself and keeps none of it, so if it quits, macOS gives the input back.

Some things do not work behind other windows:

- **Hovering, dragging and opening a menu button** need the front. When the agent comes
  to such a step, [Cursorious asks you](#when-a-step-needs-the-whole-screen).
- **Clicking at a point and scrolling** work in applications of Apple, Chromium
  browsers, Electron and Qt applications, Word and Pinta. Some others, LibreOffice
  among them, would take such a click for one at the place where your pointer is. There
  Cursorious asks for the front too. Pressing by name, filling fields and menus work
  without it.
- **You in another window of the same application:** an application has one keyboard for
  all its windows. While you are in it, the agent can press controls by name, but it
  does not click or type.
- **A web page that is covered completely** is not drawn by Chromium. The window moves
  to a free place with a small part showing, and back when the call is over. If there
  is no free place, the answer to the agent says that it may be old.

An application that brings itself to the front meanwhile, for example with a dialog, is
sent back at once. If you go to it yourself, with a click, the Dock, Command-Tab or
Spotlight, you stay there. A file or link that you open in it while the agent works may
need a second or third try. A click of the agent can change the order of the windows
behind yours. Yours stays on top.

### When a step needs the whole screen

Behind other windows only the window of the agent is reserved. In front it is always the
whole screen, so Cursorious asks first, right before the step that needs it:

> **Let the AI agent use the whole screen for “Pinta”?**
> The next step (dragging) does not work behind other windows. The window comes to the
> front. Until the work is done your mouse and keyboard do nothing in any application.
> Press Esc twice to stop.

- **Allow:** the agent goes on with that step, and the rest of the call runs in front too.
  A sign at the bottom of the screen says that it is in use. A step borrows the pointer and
  puts it back.
- **Don't Allow,** Esc or no answer within 45 seconds: the call stops there, and the agent
  is told which step it was. The steps before it have run.
- **A yes lasts as long as the screen stays reserved,** for this agent and this application
  only. That ends as soon as the agent says that a call is its last, when Cursorious asks
  you something else before a call, and otherwise eight seconds after the last call. Then
  it asks again. Calls that come meanwhile run in front as well.
- An agent can also send `"front": true` to work in front from the first step on. You are
  asked just the same.
- You are asked this with "Allow everything, don't ask" as well. That setting switches off
  the other questions only.

### See where it works

A frame marks the window the agent is using, and a second pointer with the name
of the agent glides to what it presses. Both are only a drawing: they take no
clicks and no keyboard. When the agent gets a picture, its window lights up once, as from
a camera, and for a tab in Chrome only the sign in the corner does and shows a small camera.
The drawing disappears about four seconds after the last call, or at once
when you press Esc twice. "Show its window and pointer" in the menu turns it off.

No step waits for the drawing. Filling a form took 663 ms without it and 666 ms
with it, two clicks 755 and 742 ms (medians of six).

## One tab in Chrome

In Google Chrome the agent can work in one tab while you go on in another, in the same
window. It reads the page as text, and presses, types and scrolls there. Its tab does not
come to the front, and your window is not reserved. Tabs it opens stand in a group with its
name and stay open when it is done.

![A drawing in two parts. On the left, a window of Chrome in which you type travel notes. On
the right, the agent's tab behind yours, where orders are filled in and added at the same
time.](assets/chrome-tab.gif)

A drawing, not a recording. Measured once on one Mac: in 57 seconds of typing beside a
working agent, all 986 letters arrived and the cursor never left its place. Meanwhile the
agent added 37 notes to a page, each in about 0.9 seconds.

**To connect Chrome,** choose "Connect Chrome…" in the menu. The Finder shows a folder
named `extension`, and a dialog tells the four steps:

1. Open `chrome://extensions` in Chrome.
2. Switch on "Developer mode" at the top right. It has to stay on, as Chrome switches the
   extension off without it.
3. Put both windows side by side and drag the folder onto that page.
4. A page of the extension opens. It says what is used and where it goes. Press "Agree and
   connect". Before that the extension reads nothing and connects to nothing.

The menu then says "Disconnect Chrome". That ends the connection; to remove the extension
too, use `chrome://extensions`. While Chrome is closed the menu says "Connect Chrome…"
again, but there is nothing to set up anew. It needs Chrome 125 or later.

After an update of Cursorious the extension takes its new code by itself as soon as it has
connected again. Versions up to 1.3.2 cannot do that yet: after the update from one of them,
press the round arrow on the card of Cursorious in `chrome://extensions` once. Restarting
Chrome is not enough, although the card then shows the new version. After the update from
version 1.2.0 the page of step 4 opens once too, and nothing is connected until you agree.

**To take your consent back,** click Cursorious in Chrome's "Extensions" menu and press
"Withdraw and disconnect". The connection ends at once.

Every Chrome profile needs the four steps. If one is connected already, choose "Disconnect
Chrome" and then "Connect Chrome…" to see the folder again. The first one comes back by
itself within about half a minute, and the dialog closes then. The folder stays in view.

**What you are asked:**

- Once, until you stop it or Cursorious quits: whether agents may use Chrome. They then see
  the names of the sites in all your open tabs.
- Once for each session of an agent: each site before it is read or opened, and each tab of
  yours before the agent does something in it. `mail.google.com` and `docs.google.com` are
  two sites. A frame of another site inside a page is one of its own. In a window of Chrome
  also each file of your disk that it shows; a yes counts for that one file only.
- Every time: before a page gets a file from the agent, in a tab or in Chrome's window for
  files. The question names the file, its folder, what a link leads to and the site. At most
  10 files at a time.
- Every time: a risky press, right before it, and leaving the page in a tab of yours. If the
  button stands in a list or a table, the question also says in which row.
- Always, also with "Allow everything, don't ask": a yes-or-no question of the page, leaving
  a page with text that is not saved, and giving a page a hidden file, such as `.env` or
  anything in `.ssh`, a whole folder, or a link that leads there or nowhere.

No answer within 45 seconds is a no. The sites are also asked for when the agent uses the
Chrome window without a tab.

If "Allow everything" was on before version 1.2, you are asked once whether it includes the
sites in Chrome. A no switches the setting off, for all applications. Without an answer it
stays as it is, but nothing is done in Chrome, and the next call asks again.

**The bar in Chrome** that says "Cursorious started debugging this browser" is how Chrome
shows that an extension works in a tab. It goes about eight seconds after the last call.
**Cancel in that bar is the same as Stop.** The sign in the corner names the site. Click it to
watch: the tab opens, its window comes to the front, and the agent goes on. If you
type or click in the agent's tab, the agent waits until you have paused for two seconds.

## How reliable

We ran tasks of
[Cua Driver Bench](https://github.com/trycua/cua/tree/main/libs/cua-driver-bench)
with its own test app, prompts, checkers and witness, and Claude Sonnet 5.5 as
the model.

The benchmark has 15 tasks. Ten of them have published results on a Mac, from any
tool, and those are the ten we ran, five times each, with the window in front and
the screen reserved. Each cell shows how many runs passed and the median time in
seconds. 🏆 and bold italics mark the best in a row.

| Task | Cursorious 0.15.12 | aside 1.26 | cua-driver 0.76.3 | cua-driver 0.47.10 | agent-desktop 1.2.0 | macos-harness 0.2.1 | codex-computer-use |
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
  cell that the guard for moved rows refused, sheets of a workbook that were never
  opened, and a question that opened and closed again within one call without the
  agent knowing. In the 0.15.8 series text recognition stopped working in an app
  that had run for hours; after a restart it worked again, and the cause is not
  known.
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
picture of the window, if you have switched that on, and with `"image": [x, y, width, height]`
one of that part only, much larger. A LibreOffice sheet is
returned row by row (`"A2=GNC-512 | D2=1248.6"`) with the names of the other
sheets, and a web page in Chrome or a related browser with its address. The
titles of the menus are listed too.

**`do`** runs up to 60 steps in order, then returns what `look` returns. The
first `do` in a LibreOffice workbook also returns its other sheets, up to 40
filled rows each, as their rules are often there; the sheet and cell in view are
selected again afterwards. It stops at the first problem and says which step
failed. If the window shows the
same as before, the answer says so under `unchanged`; in a tab only after presses. A control or text that has
been scrolled out of view is scrolled into view first. Of a long list of files, in the
Finder or in Chrome's window for files, only the rows in view are read, and `rows_left_out`
counts the others: press or double-click such a file by its exact name, or use `scroll`.
`cut` says that a window held more than could be read in time. A long PDF is read from the page
in view on, and `pages_left_out` tells how to reach the others. With `"open": true` it
starts the application first, if it is not running or has no
window. Only installed applications can be started, not one in a download folder.

In Google Chrome both tools take `"tab"`: `look` with `"list"` returns the open tabs with
their sites, `do` with `"new"` and `"url"` opens one behind yours, and a number from the list
works with that tab. `{"go": "https://…"}` opens another page in it. Menus and dragging do
not work in a tab. When several controls of a page have the same name, each comes with the
text of its row, and goes by that: `{"press": "Delete (in \"Buy milk\")"}`. `still_loading`
says that the page is not done yet. Equal controls that follow each other are one entry, such as
`Show#1 to #40`, and `{"press": "Show#7"}` presses the seventh. `(out of reach)` stands behind a
control that nothing can bring into view, as in a menu that is closed. Once the agent has been
told a large page, `do` gives `texts_changed` instead of `texts`: what is new and what is gone,
each with the text in front of it. `look` always gives all texts.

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
| Fill a text area with several lines, without pressing Return | `{"fill": {"Note": "First line\nSecond line"}}` |
| Fill cells in LibreOffice | `{"fill": {"B2": "paid", "C2": "12.50"}}` |
| Choose from the menu bar, without opening it | `{"menu": ["File", "Save"]}` |
| List what a menu holds | `{"menu": ["File"]}` |
| Rest the pointer (in front) | `{"hover": "Actions"}` `{"hover": [120, 80]}` |
| Click, double-click | `{"click": [120, 80]}` `{"double_click": "notes.txt"}` |
| Open the menu of something (in front, but not in a tab) | `{"right_click": "notes.txt"}` |
| Choose one more, or all up to there | `{"cmd_click": "b.txt"}` `{"shift_click": "c.txt"}` |
| Reorder a list by name (in front) | `{"move": {"item": "Milk", "above": "Bread"}}` |
| Drag one stroke (in front) | `{"drag": [[10, 10], [200, 90]]}` |
| Drag to another application (in front) | `{"drag_to": {"from": [80, 120], "app": "TextEdit", "to": [200, 150]}}` |
| Type, press a key | `{"type": "hello"}` `{"key": "cmd+z"}` |
| Type around a circle | `{"type_ring": {"center": [300, 300], "radius": 180, "items": ["12", "1"]}}` |
| Scroll | `{"scroll": [200, 200, 5]}` |
| Wait | `{"wait_text": "Done"}` `{"wait_ms": 200}` |
| Open another page (only in a tab) | `{"go": "https://example.com"}` |
| Give files to a page that asks for them (only in a tab) | `{"files": ["/Users/ada/letter.pdf"]}` |
| Close a tab the agent has opened (only in a tab, as the last step) | `{"close_tab": true}` |

A control without a name goes by its role, as `look` shows it: `"[TextField]"`, or
`"[PopUpButton]#2"` for the second of several. The numbers can change when controls come or
go.

Points are measured from the top-left corner of the window. Steps marked "in front" ask you
for the whole screen, see [above](#when-a-step-needs-the-whole-screen).

## Install

Download `Cursorious-VERSION.dmg` from the
[latest release](https://github.com/emehmet/cursorious/releases/latest), open it
and drag **Cursorious** onto Applications. It needs a Mac with Apple silicon and is
notarized by Apple.

To build it yourself instead, you need the Xcode command line tools and a recent
stable [Rust](https://rustup.rs):

```bash
git clone https://github.com/emehmet/cursorious.git
cd cursorious
scripts/install.sh
```

Open it and allow **Cursorious** in System Settings > Privacy & Security >
Accessibility. It does not need Screen Recording.

### Optional: window pictures

Some applications do not describe their controls. For those you can switch on
"Allow window pictures" in the menu. macOS then asks for the Screen Recording
permission; restart Cursorious after you allow it. The agent gets a single
picture when it asks for one. It shows the windows of that one application and
nothing else on your screen, and it is not saved to disk. Hiding keys and card
numbers does not work in pictures.

A picture of a tab in Chrome needs the same switch, but not Screen Recording, as Chrome
takes it. macOS asks for that permission all the same when you switch pictures on; for tabs
alone you can refuse it. There is no picture while a filled secret field or a frame of a
site you have not allowed is in view.

With pictures on, an application that describes nothing at all, such as GnuCash,
can be read as well: Cursorious recognizes the text in its window with Apple's
Vision framework, on your Mac. The agent gets every text with its position and can
press it by name. Small or cut-off text can be misread.

Add it to Claude Code:

```bash
claude mcp add --scope user cursorious -- /Applications/Cursorious.app/Contents/MacOS/cursorious --mcp
```

Add it to Codex:

```bash
codex mcp add cursorious -- /Applications/Cursorious.app/Contents/MacOS/cursorious --mcp
```

For the Claude desktop app add this to
`~/Library/Application Support/Claude/claude_desktop_config.json`, for Cursor to
`~/.cursor/mcp.json`, beside the servers that are there already. Then quit the application
completely and open it again:

```json
{
  "mcpServers": {
    "cursorious": {
      "command": "/Applications/Cursorious.app/Contents/MacOS/cursorious",
      "args": ["--mcp"]
    }
  }
}
```

"Copy setup text for an agent" in the menu copies all of this with the right path. You can
paste it into the conversation with your agent. Other MCP clients can start the same command
over stdio. We use Cursorious with Claude Code; the lines for the others follow their
documentation and have not been tried by us.

Several agents can be connected at the same time. One call runs at a time: a call of another
agent waits up to 20 seconds for its turn, and is then told how long the running one has
taken. A stop also ends the calls that wait. If the connection to Chrome has ended a moment ago,
as when Chrome starts again, a call waits up to 10 seconds for it before it begins.

The menu also shows the version. A click on it opens the latest release in your browser.
Cursorious does not look for updates itself.

Cursorious is also listed in the
[Glama MCP directory](https://glama.ai/mcp/servers/emehmet/cursorious), where you
can browse its tools. It runs only on a Mac, so it cannot be tried there online.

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

- The steps of a task that comes up again belong here too, for example
  `New order: press "New order", fill Customer and Product, press "Add to list".` On a test
  page such a note brought a form with six steps from 14 to 10 seconds, five runs each.

No notes were used in the benchmark runs above.

## You stay in control

- **Every application needs your yes** before an agent can read or use it. The
  approval ends when Cursorious quits or you stop it.
- **Risky steps ask every time:** controls and menu items named Delete, Send, Pay
  and similar words in English and Turkish, Quit, Cmd+Q, and Return after typing.
- **Press Esc twice to stop.** The running call ends and all approvals are
  withdrawn. The menu bar icon can do the same.
- **You can look up what was done.** "What the agent did…" in the menu lists the last 200
  calls: when, which agent, where, what it pressed or was to press, what you were asked and
  how it ended. What the agent typed is not listed, but a name or a question can contain it. The list is only kept in memory and gone when Cursorious quits.
- **The whole screen needs your yes too,** right before a step that does not work behind
  your windows. No setting switches this question off.
- **You can switch the other questions off** with "Allow everything, don't ask" in the
  menu. It is off by default, an agent has no tool to turn it on, and pressing
  Esc twice turns it off again. The agent can then press delete, send and pay
  buttons without asking you. Hidden files, which often hold keys, are still asked about
  before a page in Chrome gets them.
- **Some applications are never available,** including common terminals, code
  editors, password managers, System Settings and Cursorious itself.
- **Password fields** are not read, and typing into one is refused. In a tab of Chrome this
  is also true of fields for one-time codes and cards.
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
- Web browsers are not blocked. Think before you allow one. Only in Google Chrome you are
  asked for each site and file.
- In a tab of Chrome a page can always press its own buttons and fill its own fields. So
  one that works against the agent can also make a press or a text land on another part
  of the same page. What goes to other sites is held back, with a few gaps: a page that
  was open before the agent came to its tab, a page that is left again and again, and a
  frame that crashes and comes back in the moment of an input. A field that turns into a
  password while it is typed into can keep what was typed.
- Editors that use `designMode` cannot be typed into in a tab.
- In Google Docs the agent can type and format, but it sees the text of the document only in a
  picture, as Docs draws it. That needs "Allow window pictures" in the menu.
- Tabs work in Google Chrome only, not in Beta, Dev, Canary, Chromium or other browsers. A
  picture of a whole Chrome window needs macOS 14.2 or later.
- Chrome lets a tab go when it shows a PDF, when another extension puts a frame into the
  page, as some password managers do, or when the page opens another application in an
  unusual way. The agent is told. A tab that Chrome has put to sleep is not woken.
- A PDF or a file from your disk can only be used in a Chrome window that shows it, without
  `tab`. A page of Chrome itself, such as its settings, cannot be used. Nor can anything be
  dragged into or out of Chrome.
- In a tab only you use sign-in windows. There the agent can give a page files once the page
  has asked for them, and you are asked first. The extension from the Chrome Web Store needs
  "Allow access to file URLs" for that: `chrome://extensions`, "Details" at Cursorious.
- The agent can only close tabs that it has opened itself, and none that you are looking at
  or that holds text that is not saved.
- In a window of Chrome, without `tab`, the agent can choose files too. While
  that window is behind others it takes presses and double clicks there, but no keys, so
  no path can be typed. It can go through all your folders there and sees the names in
  them without a question. If a page holds a frame of another site, the question names the
  site of the page, although the frame may be what gets the file.
- Whether a file is hidden goes by the dots in its path, so keys in a file with a plain name
  are not noticed. With "Allow everything" on, a file in Chrome's window for files is also not
  asked about when that window does not tell which one is chosen.
- The row of a button in a tab is found where the page marks its lists and tables as such.
  Otherwise buttons with the same name are told apart by `#2` only.
- Calendars and similar pop-ups of Chrome are filled in by value, not pressed.
- While a call runs in a tab, also while it asks you something, links that you click there
  yourself open no new tab, unless you hold cmd. The page also believes that it is being
  looked at, so a chat may mark messages as read. Until the tab is let go, pages that need
  a service worker, such as some that work offline, may not load.
- Nobody asks about unsaved text when you quit Chrome or close the agent's tab during a
  call, or when a page goes back to one that Chrome has kept. Nor when a page changes its
  view without loading a new one; only the page itself can ask then.
- "Back" in the agent's tab loads the page again.
- A question of the page can bring Chrome to the front for a moment. So can a page that
  opens a tab in an unusual way, and one request to that address may have gone out by then.
- Your questions show titles and addresses of tabs as they are, also when something private
  is in them. The agent sees a title once you have allowed the site.
- In a tab, password fields, one-time codes and card fields are hidden, also where the page
  repeats them. Not recognised are a secret that is split up or encoded, one that you type
  while a call only waits, one that the page takes out of its field before it shows it, and
  a password that was already being shown when the agent came.
- Without `tab`, through the window, only password fields are hidden, not one-time codes,
  card codes or a password that is being shown. The list Chrome shows after a download can
  stop the work until you close it, and a frame of another site that appears in the last
  moment before a press can get it.
- Windows on another desktop (Space) are usually not listed.
- Some applications, Pinta among them, do not describe their controls to macOS.
  There the agent needs window pictures.
- The screen has to be unlocked.
- While a password field has the focus, or an application such as Terminal has Secure
  Keyboard Entry on, macOS hides key presses from other programs. Esc twice does not
  reach Cursorious then. Click Stop or use the menu bar icon instead.
- Behind other windows an item of a pop-up button is picked by typing its name, and the
  letters may pick another one on the way. Cursorious therefore does this only while its
  questions are off. Otherwise it asks you for the front and opens the menu there.
- The first time an application has to be read from pictures after an installation, macOS
  prepares its text recognition. That can take from half a minute to a few minutes, and
  no other call is taken meanwhile.
- Input that is sent to a window uses functions that Apple does not document. A
  macOS update can break them. With `"front": true` the real pointer still works then.
- Only tested on one Mac so far. Windows and Linux are not supported.

## Development

```bash
cargo test
cargo clippy --all-targets -- -D warnings
node --test extension/test/
scripts/store.sh   # the zip for the Chrome Web Store, in dist/
cargo build && node tests/chrome/run.js shot   # in a Chrome of its own, which shows a window
cargo build && node tests/finder/run.js   # in a folder and windows of its own in the Finder
```

| File | Purpose |
|---|---|
| `src/ax.rs` | Reads windows and presses controls through Accessibility |
| `src/cursor.rs` | Hiding the real pointer while a step uses it |
| `src/direct.rs` | Input for one window, also behind others |
| `src/guard.rs` | Keeps the user's window in front |
| `src/owners.rs` | Notes which windows of an application are the agent's and which are yours |
| `src/cover.rs` | Keeps a dialog under the pointer from coming to the front |
| `src/show.rs` | The frame and the pointer of the agent |
| `src/lock.rs` | Reserves the window or the screen while the agent works |
| `src/tap.rs` | Holds the user's clicks and keys back |
| `src/hands.rs` | Runs the steps of a call |
| `src/launch.rs` | Starts an application |
| `src/image.rs` | Optional window pictures and the text in them |
| `src/mouse.rs` | Pointer events |
| `src/notes.rs` | The user's notes for single applications |
| `src/history.rs` | The list of what agents have done, in memory only |
| `src/setup.rs` | The setup text for agents and the link to new versions |
| `src/policy.rs` | Blocked applications and risky steps |
| `src/consent.rs` | The approval dialog |
| `src/stop.rs` | Double Esc |
| `src/server.rs` | MCP, the socket and the stdio bridge |
| `src/chrome/` | Work in one tab of Chrome, and the sites you have allowed |
| `extension/` | The Chrome extension, which carries out what the app decides |

## License

[MIT](LICENSE). Parts are derived from OpenDive, copyright its contributors, and
the way input is delivered to a window follows
[Cua Driver](https://github.com/trycua/cua/tree/main/libs/cua-driver), copyright
Cua AI, Inc. Both are also under MIT.

Cursorious is an independent project. It is not affiliated with OpenDive, Cua, the
Cursor editor, Anthropic, Apple or any film.
