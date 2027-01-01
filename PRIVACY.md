# Privacy

Last changed: December 29, 2026. This covers the Cursorious application for macOS and the
Cursorious extension for Google Chrome.

**In short:** Cursorious has no server, no account, no advertising and no statistics about you. What
an AI agent reads on your Mac goes to the agent that you have connected yourself, once you have
allowed it. The makers of Cursorious receive none of it.

## What the extension uses

The extension does nothing before you agree on its own page. After that it uses:

- **Addresses and titles of your open tabs**, so that you can be asked about them and the agent can find one.
- **The contents of a tab that you have allowed**: its text, the names and values of its controls,
  dialogs of the page, and pictures of it if "Allow window pictures" is on in the application.
- **What happens in such a tab while an agent works there**, such as a new page, a download that
  begins, or that you are typing, so that the agent can wait for you.

It uses this for one purpose: to let your agent read and use the tabs you allow. It keeps only
whether you have agreed and, for a moment after an update, the number of the new version. It loads no
code from the internet, and it does not read cookies.

## Where it goes

1. The extension passes it to the Cursorious application on the same Mac, through Chrome's native
   messaging. It goes to nobody else.
2. The application passes on to your agent only what you have allowed. Once you have allowed an agent to use
   Chrome, it sees the names of the sites in your open tabs. It gets titles and contents of a site
   after you have allowed that site.
3. **Your agent usually sends what it reads to the provider of its model**, for example Anthropic
   for Claude. What happens there is up to that provider and your settings with it, not to
   Cursorious. Allow only what you are willing to share.

If you switch on "Allow everything, don't ask" and answer yes for Chrome, agents get all sites and
the files shown in Chrome without a question.

When a page asks for a file and Chrome shows the window for choosing one, an agent that may use that
site can look through your folders there and sees the names in them, not the contents. The page gets a file only after you
have been asked with the names of the file and the site, unless "Allow everything, don't ask" is on. Hidden
files, which often hold keys, are asked about even then, as far as the name of the file is known.

## What is held back

Password fields, one-time codes and card fields are not told to the agent in a tab, and there is no
picture while a filled one can be seen. Text that looks like an API key or a card number is hidden.
These are safeguards with gaps, which the
[README](README.md#limits-you-should-know) names. Other private text is not recognised.

## What the application uses and keeps

The application reads other applications through macOS Accessibility, and takes pictures of their
windows if you allow it, in the same way: for your agent, after your yes. It opens no network
connection of its own; the menu item with the version only opens a page in your browser.

On your Mac it keeps your settings, the notes you write under "Edit app notes…", and a small file that
lets Chrome find it. Your approvals are kept in memory only and end when Cursorious quits or you stop it.

The list under "What the agent did…" is kept in memory only too: the last 200 calls with their time,
the agent, the application or site, the names of what was pressed or filled in, the questions and your
answers. What the agent typed is not listed, but a name or a question can contain it. It is not written to the disk, no agent can read it, and it is gone
when Cursorious quits.

## No sale, no other use

Nothing is sold, used for advertising or credit decisions, or read by the makers of Cursorious. The
use of information received from Chrome's interfaces follows the
[Chrome Web Store User Data Policy](https://developer.chrome.com/docs/webstore/program-policies/policies),
including the Limited Use requirements.

## Ending it

- Withdraw your consent on the extension's page, or remove the extension in `chrome://extensions`.
- Press Esc twice or choose Stop to withdraw all approvals.
- Delete the application to remove it. What an agent has already read stays with the agent and its provider.

## Changes and questions

Changes appear in this file, whose history is public. Questions:
[open an issue](https://github.com/emehmet/cursorious/issues). Please put nothing private in it.
