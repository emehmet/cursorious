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

Buttons are pressed by name, so this also works while the window is in the
background.

## How reliable

We ran seven of the ten tasks of
[Cua Driver Bench](https://github.com/trycua/cua/tree/main/libs/cua-driver-bench),
three times each, with its own test app, prompts and checkers, and Claude
Sonnet 5.5 as the model. The window was in front. The first five rows come from
a run where a person answered the approval questions. The last two were run
later with the questions off and window pictures on. We used a small runner of our own, so this is not an
official result.

| Task | Passed | Median time |
|---|---|---|
| Reorder form with a notification (IR-02) | 3 of 3 | 10 s |
| Two edits with "save changes?" prompts (IR-03) | 3 of 3 | 25 s |
| Web sign-up with a cookie banner (IR-04) | 3 of 3 | 20 s |
| Reorder a list by dragging (MB-09) | 3 of 3 | 12 s |
| Button that only appears on hover (MB-10) | 3 of 3 | 12 s |
| Two-step form with a permission prompt (IR-01) | 3 of 3 | 16 s |
| Read a tooltip of a drawn icon (MB-11) | 3 of 3 | 13 s |

Earlier runs of those two tasks did worse. IR-01 passed 2 of 3: in one run the
test app's permission prompt was answered before the agent acted, most likely by
the person at the Mac. MB-11 passed 0 of 3 without window pictures, because its
icons and tooltip exist only as pixels.

Other tools also
[pass all seven](https://huggingface.co/datasets/earakely-scale/CuaDriverBench-AgentEnv).
The three multi-app tasks, and working while someone else uses the Mac, have
not been tested.

## Tools

**`look`** returns the front window of an application: title, size, displayed
text, control names with their current values, and named areas. With
`"positions": true` it adds where each one is. With `"image": true` it adds a
picture of the window, if you have switched that on.

**`do`** runs up to 60 steps in order, then returns what `look` returns. It
stops at the first problem and says which step failed.

```json
{
  "app": "Calculator",
  "steps": [{ "press": ["All Clear", "4", "5", "Add", "1", "8", "Equals"] }]
}
```

| Step | Example |
|---|---|
| Press controls by name | `{"press": ["Bold", "Save#2"]}` |
| Fill text fields and check the result | `{"fill": {"Full name": "Ada", "Seats": "4"}}` |
| Rest the pointer | `{"hover": "Actions"}` `{"hover": [120, 80]}` |
| Click, double-click | `{"click": [120, 80]}` `{"double_click": [120, 80]}` |
| Drag one stroke | `{"drag": [[10, 10], [200, 90]]}` |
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

Add it to Claude Code:

```bash
claude mcp add --scope user cursorious -- /Applications/Cursorious.app/Contents/MacOS/cursorious --mcp
```

Other MCP clients can start the same command over stdio.

The script signs the app with a Developer ID or Apple Development certificate
if your keychain has one. Without a certificate the signature changes with
every build, and macOS will ask for the permission again after each one.

## You stay in control

- **Every application needs your yes** before an agent can read or use it. The
  approval ends when Cursorious quits or you stop it.
- **Risky steps ask every time:** controls named Delete, Send, Pay and similar
  words in English and Turkish, Cmd+Q, and Return after typing.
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
- Some applications, Pinta among them, do not describe their controls to macOS.
  There the agent has to work with points, and needs window pictures to find
  them.
- Only tested on one Mac so far. Windows and Linux are not supported.

## Development

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

| File | Purpose |
|---|---|
| `src/ax.rs` | Reads windows and presses controls through Accessibility |
| `src/hands.rs` | Runs the steps of a call |
| `src/image.rs` | Optional window pictures |
| `src/mouse.rs` | Pointer events |
| `src/policy.rs` | Blocked applications and risky steps |
| `src/consent.rs` | The approval dialog |
| `src/stop.rs` | Double Esc |
| `src/server.rs` | MCP, the socket and the stdio bridge |

## License

[MIT](LICENSE). Parts are derived from OpenDive, copyright its contributors,
also under MIT.

Cursorious is an independent project. It is not affiliated with OpenDive, the
Cursor editor, Anthropic, Apple or any film.
