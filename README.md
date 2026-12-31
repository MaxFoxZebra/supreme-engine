# CV Studio

The eyes of a CV written by an AI.

Claude or ChatGPT reads the posting and writes the YAML, through an MCP server
that ships inside this app. Point it at your mail as well and it keeps the
application tracker in step with your inbox, without this app ever touching a
Google account. CV Studio renders it, shows you the page and what it
costs in space, and lets you fix by hand what is quicker pointed at than
described: click a block on the page and you are editing it. When the model
changes a file you have open, the app notices and offers you its version.

It works perfectly well on its own, too: a local CV editor with live PDF
preview, built on [RenderCV](https://github.com/rendercv/rendercv) and
[Typst](https://typst.app).

Everything runs on your machine, with no account, no server, no telemetry,
which matters more once a model is editing the files, not less. Your CVs are
plain YAML in a folder you own, with no database between you and them, so you
can read, grep, diff, back up and version them without this app, and take them
somewhere else whenever you like. Applications are too: one YAML file each in
`tracker/` beside them, and they export to JSON or CSV for a spreadsheet. Both
halves only ever touch that folder.

Connecting a client is one button in **Settings → AI clients**: Claude Desktop;
OpenAI, where the same config file covers the ChatGPT app, the Codex CLI and the
Codex IDE extension; Hermes Agent, where one config covers Hermes Desktop, the
TUI and the CLI; or Mistral Vibe. See [MCP.md](MCP.md) for what the model can
and cannot do.

## Install

Download the installer for your platform from Releases.

Windows installs per-user, so there is no admin prompt.

Neither build is signed by its platform vendor, so the first launch needs one
extra step:

- **macOS**: drag CV Studio to Applications, then run this once:

  ```bash
  xattr -dr com.apple.quarantine "/Applications/CV Studio.app"
  ```

  It opens normally after that. Until you do, macOS says the app is **damaged
  and can't be opened**, which is what it reports for anything downloaded that
  Apple has not notarized. The app is not damaged and the command disables
  nothing system-wide: it clears the flag macOS put on that one download.
  Right-click → **Open** was the old way around this and macOS 15 removed it.
- **Windows**: SmartScreen may show "Windows protected your PC". Choose
  **More info → Run anyway**.

Nothing else is required. Python, RenderCV, Typst and the fonts are all bundled.

## Using it

On first launch it creates a workspace at `~/Documents/CV Studio` with a starter
CV, and walks you through a short setup: import a CV you already have (a PDF or
your LinkedIn export) or start blank, your name and contact details at the top,
the theme it prints in, shown on your own rendered page as you choose, and an AI
client to connect. Each step can be skipped, and **Settings → Workspace → Run
setup again** brings it back. Under *Skip setup*, **Try it with sample data**
opens the app on a made-up search of sixty-odd applications, with CVs, letters
and translations, in a folder of its own: your workspace is never touched, and
*Back to my workspace* in the title bar returns you to it.

![Applications, with Next up above the list](docs/screenshots/applications.png)

There are four tabs across the top, and beside them a search field: `Ctrl`/`⌘`
+ `K` from anywhere. It finds applications by company and role, documents by
name and by what is written in them, the words inside postings and notes, and
places in the app (Settings › Notifications is a few letters away). Before you
type, it offers what you opened last.

**Applications** is home, and it is the `tracker/` folder. The list takes the
middle: company and logo, role, where it was found, the documents written for
it, status, when it was sent and when to follow up. Down the left, *Attention*
gathers what needs you (an interview soon, a follow-up due, no reply for a
fortnight), with the statuses and saved views under it. Above the list,
**Next actions** says what to do now, most urgent first, each with the button
that does it: an interview coming (*Prepare*), a follow-up late (*Write
follow-up*), an offer to answer, a thank-you after yesterday's interview, a
draft left sitting. Beside it, this week in seven days, with the interviews
this week, what you sent and how many are waiting on a reply.

**New jobs from your scans.** A search that runs every morning, a scheduled
task in Claude or another AI client, can hand CV Studio the postings it found.
They wait above the list, and as a count on the tab, until you go through them
one card at a time: the company, the role, where, when it was posted, and the
search's one line on why it fits. Drag the card right (or press `→`) and it
becomes an application, its posting read from its link; drag it left (`←`) and
it is not offered again; `↓` leaves it for later, and `Z` takes the last one
back. What a search found is kept in a spreadsheet in your workspace, one row a
job with the day it was found and what you decided, which you can open, sort and
annotate in Excel; any spreadsheet a search leaves in that folder is read,
whatever its columns are called.

Click a row and the application opens beside the list, and `↑` `↓` walk through
them without closing it. Its facts sit in one card: status, follow-up date, how
good a fit it is, where you found it and the language the posting is in.
Under them, **Interviews**, one row per round: what kind (screen, technical,
final), when, in the zone the invitation gave it in, and with whom. The next one
is open to edit, with *Add to calendar*, *Passed* and *Didn't pass*; the next
undecided round is the interview the calendar, the reminders and your AI client
see. Under that, the CV and cover
letter written for it, as pages; opposite, your notes and **the posting**, saved
as text with its headings and lists, because adverts come down and a tailored
CV and a letter are written against it. Not saved yet, that card is where you
paste it.

Under your notes, **People**: the recruiter, the hiring manager, whoever
referred you, with their email and when you last wrote. A follow-up, a thank-you
after an interview or a question about next steps is drafted from the
application, in its language, and opens in your own mail app; sending a
follow-up can move the reminder a week on. **Export both** puts the CV and the
letter in one PDF (the CV first) for forms that take a single file, or in a zip,
named for you, the company and the role.

**Documents** is the base CV and everything written from it. The **base CV** is
the one every tailored copy starts from: an application with no CV offers one,
and a click copies the base, names it after the company and role, attaches it
and opens it. Every field you then change is marked as differing from the base,
and its **Changes** tab writes every difference out beside the page.
With **CVs in more than one language** turned on (Settings → Language & region),
the base has a tab per language, each saying what it is missing since the
source changed. Cover letters are Markdown with a short header, printed in the
look of the CV they go with. Everything on a letter's page is edited on the page:
the letterhead, the subject, the body and the signature. The body is full
Markdown, and all of it prints: headings, bullet and numbered lists at any
depth, quotes, rules, code, tables, bold, italic, strikethrough and links, from a
toolbar or typed as Markdown (`# `, `- `, `1. `, `> `), with find and replace. A letterhead changed there is for that
letter only; the CV keeps its own.

![The editor, with the page and its outline](docs/screenshots/editor.png)

**The editor** is not a tab you pick. Opening a document takes you to it, and
`← Applications` (or `Esc`) takes you back to the application it was written
for. The left rail lists your documents, the base CV first with its translations
under it, and below them an outline of the open one. The rendered page is always
on screen; the tabs choose what stands beside it.

**Page** gives it the whole pane and you edit the document on the document:
click any block and a card opens beside it with that entry's fields, the page
stepping aside to make room the way a word processor makes room for a comment.
Arrow keys walk the card from block to block. **Form** and **YAML** put the
fields, or the source, beside the page, which re-renders as you type. Selecting
an entry in one view selects it in all of them.

| | |
|---|---|
| **Page / Form / YAML** | The page on its own, or the page beside every field at once, or beside the raw file with syntax highlighting |
| **Changes** | On a tailored CV, every way it differs from the base it was copied from, beside the page: a reworded bullet as the words taken out, struck through, and the words put in, underlined; an entry added or removed whole; each numbered, with the same number on the block it changed on the page. What is not listed is listed too, as the same word for word. Undo any one to put back what the base says |
| **Add and remove** | Sections and entries, from the Form. Blank entries are built from RenderCV's own models, so a half-filled one still renders |
| **Click the page** | Every block on the rendered page is a target: click the job you are reading and its fields open beside it, with `+` and `−` to add or drop a bullet |
| **Page budget** | Page count, the word count an ATS reads, and how full the last page is, measured off the render |
| **ATS check** | The text an applicant tracking system actually gets out of the PDF, what in it will not parse, with a one-click fix for the common ones, and which of the posting's keywords the CV uses. A count, not a score: there is no universal ATS score to compute |
| **Design** | Theme, typeface, size and colours, a photo if you want one, and every other RenderCV option, with what each costs in pages. One design for all the languages of a CV |
| **Render** | Or `Ctrl`/`Cmd` + `S`. The status bar reports how long it took |
| **When the model edits** | The app watches the files it has open. No unsaved work: it reloads and says so. Unsaved work: it asks, rather than saving over what the model wrote |
| **What the model changed** | A mark beside every field it wrote, with what the line said before, and a second mark for every field that no longer matches the base. Neither is in the YAML, so neither prints |
| **History** | Every version of the document, kept as it changes: when, and who made it (you, Claude, Codex, or an edit made outside CV Studio). Pick one to see what it changed, or how it differs from now, and restore it. A restore is a version of its own, so nothing in between is lost. Applications have the same, under *Every version* on the application |
| **Review what it changed** | Until you have looked, a document an AI client wrote says so, on every list that shows it and in a bar over it. **Review changes** shows each change as the words it took out, struck through, and the words it put in, underlined: on a letter, marked on the page itself; on a CV, entry by entry, and on a CV it tailored from the base, compared with the base, in the Changes tab. Keep or undo each one, or all of them. Undo puts back only what that change touched |

**Funnel** is the whole search at a glance: sent, heard back, interviewed,
offers and accepted, with the rate between each and the biggest drop marked.
Under it, where every application went, drawn as flows, with the ones still in
play moving; momentum week by week; the applications still in play; which
sources lead to interviews; and how long employers take to answer. Clicking a
stage lists those applications.

![The funnel](docs/screenshots/funnel.png)

**Calendar** opens on the next interview, with a countdown and a clock in your
time and one in theirs, a month tinted by how busy each day was, and every live
application as a lane across eight weeks. **Month** and **Week** are behind it;
drag an interview or a follow-up to move it. **Export .ics** puts the interviews
in the calendar you already use.

![The calendar](docs/screenshots/calendar.png)

**Settings** holds the rest:

- **Language & region.** The app speaks English, French, Spanish and Brazilian
  Portuguese, following your system unless you choose. Your time zone, on a
  small map of the world: interviews somewhere else show in your time with
  theirs beside it.
- **Notifications.** Off until you turn them on. Before an interview (10
  minutes, an hour, both, or the day before), and once a day at the hour you
  pick for the follow-ups that are due, and when a search leaves new jobs. With
  them on, closing the window keeps
  CV Studio in the tray so they still come, and it can open at login.
- **Editor.** Live preview, the theme for new documents, the accent colour, and
  light or dark. The rendered page stays white either way: it is a document,
  not a surface.
- **Browser.** A *Save to CV Studio* button to drag to your bookmarks bar. On a
  job page it opens a small CV Studio window with the role, the company, the
  place, the salary and the posting already read from the page, and saves them
  as an application; a link you already track gets its posting saved instead of
  a duplicate. Nothing leaves your computer.
- **Job scans.** The folder the morning searches leave their spreadsheet in,
  how many jobs are waiting, and the instructions for a scheduled task in the
  Claude desktop app that searches every morning and hands what it finds to
  CV Studio.
- **Workspace.** Where your files are, backups (one a day, the last fourteen
  kept, outside the workspace, with *Back up now* and *Restore…*), and exports of
  your applications as JSON or CSV. A deleted application goes to a trash for
  thirty days, and the toast that says so has *Undo*. *Recent changes* lists
  the latest versions of every CV, letter and application, and who made each.
- **AI clients.** Whether Claude, OpenAI, Hermes Agent and Mistral Vibe are wired
  up to this workspace, and a button to do it.

Your settings are kept beside the app, not in the workspace, so a workspace
copied to another machine carries your documents and not your window.

### On two computers

The workspace is `Documents/CV Studio`, and everything in it is a plain file,
applications included, so a sync client copies it the way it copies anything
else. If your Documents folder is already kept in step (OneDrive's folder
backup on Windows, iCloud's Desktop & Documents on a Mac), CV Studio on a
second computer opens the same workspace. The index that keeps a long list
quick, the backups and your settings stay on each computer; connect your AI
client on each one too.

Change one application on both computers before they have synced and the sync
client keeps both files; CV Studio shows the newer and leaves the other in
`tracker/` for you to compare or delete. Nothing else is shared between the
two, so nothing else can clash.

## Connect it to Claude Desktop

CV Studio ships an MCP server, so an AI client can read, edit and render your
CVs. `render_cv` returns the rendered page as an *image*, so the model can
actually look at the result rather than guessing from the source.

It can also keep the tracker up to date. Given a mail or calendar connector of
its own, it reads the replies, works out which application each belongs to, and
moves the status once you have agreed. CV Studio itself never touches a Google
account; everything arrives through the client. The one request it ever makes
is for a company's logo, from that company's own website, when a model adding
an application passes it the site. It
cannot delete an application, rename one, or overwrite your notes, because no
tool takes those arguments.

See [MCP.md](MCP.md) for the config and the full tool list. It comes with the
app, so there is nothing extra to install. On Windows it runs from a copy of its own, so updating CV Studio never cuts off a
conversation in Claude.

**Only Claude Desktop, no app?** Each release also has a Claude Desktop
extension, `CV-Studio-<version>-<macos-arm64|macos-x64|windows-x64>.mcpb`.
Double-click it and Claude Desktop installs CV Studio, asks which folder to
keep your CVs in, and keeps it up to date from then on. Everything in the
chat works the same; the app's screens (the tracker board, the editor,
backups) are what you go without. Pick `Documents/CV Studio` and the app,
installed later, opens the same folder. Use the extension or the app's
*Connect*, not both: the app sees the extension and will not add a second
copy.

The skills (applying from a job link, catching the tracker up from your inbox,
preparing an interview) come with the app. Connecting Codex, Mistral Vibe or
Hermes puts them in that client's skills folder. In Claude Desktop they are
one plugin: Customize → Plugins → Add → Add marketplace, and enter
`MaxFoxZebra/supreme-engine`.

## Why it looks the way it does

**Page count is shown because it is the constraint that matters.** A CV that
spills onto a third page gets skimmed differently, and you cannot see that in a
text editor.

**The ATS word count** reflects what an applicant tracking system actually
extracts from the PDF, not what you see on screen. RenderCV emits tagged PDFs
with a real text layer, which is what makes them parse correctly.

**Errors come with an explanation.** The two that catch everyone: a colon
followed by a space inside a bullet (YAML reads it as a new field), and a phone
number that is well-formed but not actually dialable in its country. Both are
explained where they happen, with the line number when there is one.

**One accent colour, used once per region.** Ochre marks the selected item, the
primary action, or the live metric, never three things at once. Everything else
is neutral, so what it marks is never in doubt.

## Building from source

See [BUILD.md](BUILD.md). In short: freeze the Python with PyInstaller, build
`cvstudio-mcp` with cargo, put both in `src-tauri/server-dist`, then
`npx @tauri-apps/cli build`. The GitHub Actions workflow in `.github/workflows`
does all of this for Windows, Apple Silicon and Intel Macs.

## Architecture

The app is Rust (Tauri v2), and uses the system's webview rather than bundling
Chromium. Its core keeps the applications, the history, the job scans, the
backups and every change to a file, and answers the interface inside the app:
no web server, no port. The MCP server AI clients start is built from the same
core, so the app and the chat follow the same rules.

Drawing a page is Python's work: RenderCV, frozen with PyInstaller, which the
core speaks to over a pipe. Editing a CV's YAML is too, since round-tripping
through ruamel preserves the comments in your files, which a Rust YAML crate
would silently discard.

## Licence

MIT. Bundles RenderCV (MIT), Typst (Apache-2.0), the RenderCV font set and
IBM Plex (SIL Open Font License / Apache-2.0). See [LICENSE](LICENSE) and
[THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).
