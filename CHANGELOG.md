# Changelog

What changed in each release, written for the person installing it. The commit
history has the reasoning; this has the effect.

The release workflow reads this file: the section matching the tag becomes the
release notes on GitHub and the text the app shows when an update is waiting.
A version with no section here falls back to the commit subjects since the last
tag, so a release is never published with nothing said about it.

## 0.51.0

- CV Studio's core is rewritten in Rust: applications, history, reviews, job
  scans, backups, search and documents. Python now only draws the pages and
  edits CV files. Your files stay as they are, with nothing to convert.
- The app no longer runs a web server on your computer. Its window talks to it
  directly. Only the "Save to CV Studio" bookmark still has a small listener,
  which can save a posting and nothing else. The HTTP API for scripts went with
  the server, and its page in Settings; the connector does the same things.
- The connector AI clients use is a new program with the same tools and views.
  Clients set up before keep working, and the app points them at the new one
  the first time it opens.
- In clients that support it, you can attach your CVs, letters and
  applications to a message, and CV Studio asks you directly before it
  replaces a posting or adds a second application at the same company.
- Your base CV stays your base CV once you tailor or translate it. Before, the
  first copy left CV Studio saying you had none.
- A tailored CV that names an employer, title, date or number your base CV does
  not have is pointed out, to Claude and in the app, so nothing made up slips
  through.
- An AI client cannot move an application, or add one as already sent, before
  you say yes. Clients that can ask you directly do.
- An AI client that filters by something that does not exist, or misspells a CV
  field, is told so instead of getting a wrong answer.
- In the PDF, a job's dates now come right after its title in every theme, which
  is the order applicant tracking systems read. The page looks the same.
- French CVs print "févr. 2022" and "Langues :", and Spanish and Portuguese
  months are written as they should be.
- In a letter, your LinkedIn address no longer breaks in two at a hyphen, and
  the text is aligned as in your CV.
- The Claude extension starts on a Mac again. Before, it stopped at once with
  "Failed to load Python shared library". Install the new one over the old.
- Your job search's numbers no longer freeze in the chat in French.
- The connector has 26 tools instead of 38, and shorter instructions, so each
  request to your AI client carries less text. Nothing it could do is gone. If
  you wrote your own prompt naming a tool, these changed: `job_alerts` and
  `calendar` are `today`; `list_cvs` and `design_options` are `workspace_info`;
  `create_letter` is `write_letter`; `job_scans` is `list_jobs`; `save_person`
  and `set_company_logo` are `update_job_tracking`; `get_interview_prep` is
  `read_job`; `restore_version` is `write_cv`; and the three translation tools
  are `translate_cv`. Scripts that call the old names keep working until the
  next release.
- Your first CV is drawn without a connection. Before, a computer that had
  never drawn one had to download an icon package first, and could not without
  it. CV Studio also no longer asks once a day whether RenderCV has a newer
  version.
- Undo in the Changes tab keeps you in that tab, however quickly you press it.
- The Good match is easier to read, in the dark and when it is out of date.
- A CV that names no theme renders, in the default one.
- A smaller download.

## 0.50.4

- The contact phone SVG icon in theme headers is now the WhatsApp logo.

## 0.50.3

- Applications table rows display a minimalist country flag, country name, and
  offer language code (`[🇫🇷 France · EN]`), and the detail header shows the full
  location and language the job offer was written in.
- The job posting is kept expanded by default in the application detail card.
- User preferences for Applications table sorting (column and direction) are
  remembered and restored across sessions.

## 0.50.2

- Match scores now use five colour bands: Top (`9+`) with an animated iridescent
  ring and shimmer, Strong (`7–9`) in green, Good (`5–7`) in blue, Fair (`3–5`)
  in yellow, and Weak (`< 3`) in red.
- Base-CV match scoring uses a fairer curve and updated rubric so solid
  real-world candidates aren't penalised for minor wishlist gaps.
- The full five-criteria Match breakdown stays visible directly inside the Match
  card on the application detail page.

## 0.50.1

- The application detail page groups every section — status and dates, match
  score, documents, changes from the base CV, history, interviews, people,
  notes, and the posting — into separated cards instead of one flat column.
- Long blocks stay out of the way until you ask for them: "Changed from the
  base" shows which sections changed as compact chips with a one-click button
  to open the side-by-side comparison, and the saved job posting opens on click.
- The old five-point Fit bar is gone from the application header so the ten-point
  Match score is the single score everywhere.
- The Applications table scales its columns dynamically across narrow and wide
  windows and sizes the score ring to sit cleanly beside the status dot.

## 0.50.0

- Every application can have a match score out of 10: how well your base CV
  fits the posting, as your AI client judges it. Ask it to "score my
  applications against my base CV". It rates the posting's requirements, the
  experience asked for, the skills, the domain and the practicalities (place,
  languages, contract) from 0 to 5 with a reason for each, and CV Studio
  weights them into the score, so two clients' scores mean the same thing.
- Applications has a Match column, right after the role: the score in a ring
  coloured by band (strong from 8, good from 6.5, fair from 5, weak below).
  Click its header to sort the best first, or filter by band, or by "Not
  scored", in the new Match group on the left. An application shows the
  breakdown: each rating and why, what is strong and what is missing.
- A score fades and says so when it is out of date: your base CV was edited,
  or the posting changed, since it was scored.
- Sent applications stand out: "Applied · awaiting reply" is a blue badge with
  a tick, and interviews and offers have badges of their own colour, where a
  draft stays a quiet dot.
- A scheduled job scan can score every job it finds: the score shows on the
  card and in a Score column of the scan spreadsheet, and comes along when
  you add the job. To have the best ones added for you, say so in the task:
  "add the ones scoring 8 or more with decide_job_scan, and leave the rest for
  me". The task CV Studio gives you to copy has that line, in brackets.

## 0.49.9

- Saving no longer fails at random when two things happen at once, like a
  save landing while the Design panel previews a theme, or Claude reading a CV
  while you edit it. The app read and wrote every CV through one shared
  object that two requests at the same moment broke for each other, and the
  edit or the preview was lost.
- Export PDF… works in the app again: clicking it did nothing. It now saves
  the PDF in your Downloads folder and shows it there, as a browser would.
  The other exports do the same: a letter's Export, Export both, the
  applications as CSV or JSON, and calendar files.
- When the CV page does not show in the chat, CV Studio's connector now
  records how far it got: whether Claude said it can show the page, whether it
  fetched it, whether the page got your CV, and whether it started. It is in
  Claude's log for CV Studio and in `.cvstudio-mcp-views.json` in your
  workspace.

## 0.49.7

- Gemini CLI is in Settings → AI clients and on the first-run screen: one click
  writes CV Studio's MCP connector to `~/.gemini/settings.json` and installs
  its skills into `~/.gemini/skills`, and changes Gemini makes are marked with
  its own badge in History and Changes.
- On the base CV, a "Tailor a copy…" button in the document bar starts a
  job-specific copy in one click, and the Base CV chip is highlighted so it is
  always clear whether you are editing the master CV or a tailored fork.
- Interviews on the Calendar and application rows in the Funnel now have an
  "Open CV" action that jumps straight to that job's tailored CV in one click,
  and `Alt+1`–`Alt+5` switch directly between views.
- In Applications, the search box and "+ New Application…" stay reachable while
  an application's detail pane is open, the CV editor's outline and document
  switcher scroll independently, and MCP activity and background edits sync
  live across every view.

## 0.49.6

- The CV page shows in the chat in Claude on Windows. Claude Desktop for
  Windows keeps its own copy of its settings, and every update of CV Studio
  pointed the other copy at the new connector. So Claude kept starting the
  connector of an older version, from before Claude was told about the page,
  and you only saw a thumbnail beside "Used Cv-studio". CV Studio now updates
  the copy Claude reads. After installing this version, open CV Studio once,
  wait a minute, then quit Claude completely (right-click its icon by the
  clock, Quit) and open it again.
- Settings → AI clients says when Claude is still running an older
  connector than this version's ("Restart needed"), and which version it is.

## 0.49.5

- In the chat, Undo all, Keep and the rest of the page work again at the end
  of a tailoring run. On the page that checks the CV against the posting, a
  click anywhere opened "Add evidence for…" on a missing keyword instead.
- "Show me my CV" gets you CV Studio's page in the chat, the one you can
  click to change. A new skill claims it, and Claude is told that the older
  CV Studio skills (cv-studio, cv-studio-resume, cv-studio-tracker and the
  rest, from before the app) are superseded. If you still have those in
  your Claude account, remove them.
- CV Studio itself opens beside the chat. Ask Claude to open CV Studio, or
  press CV Studio on a CV's page or an application's card in the chat, and
  the whole app is there, on that document: the editor, Design, history,
  your applications. It works without the desktop app, so it is there too if
  you only installed CV Studio's Claude extension.
- What you start in the chat can finish there:
  - Tell Claude how an interview went, or press Passed or Didn't pass on
    the application's card in the chat.
  - Say yes or no to jobs your morning searches found.
  - Tell Claude which CV is your base CV.
- Today in the chat lists what the app's Next actions does: changes Claude
  made to a CV or letter you are about to send, drafts left sitting, and new
  jobs from your searches.
- Claude knows whether you have the CV Studio app, and no longer sends you
  to it if you only have the connector.
- An application whose interview round already has its outcome no longer
  shows under "Interview, no outcome", in the app or in the chat.

## 0.49.4

- Your own edits no longer count as Claude's. A field you change in the app
  after Claude changed the CV stays yours, and "Undo all" takes back only
  Claude's changes.
- A CV and a cover letter with the same name no longer overwrite each
  other's files. Rendering the letter used to delete the CV's pages, and
  "Export both", the ATS check and the thumbnail could then use the letter
  in place of the CV.
- A CV file that is empty, or caught while another program was writing it,
  is no longer overwritten with nothing by a save.
- CV Studio's own records (your base CV, which CV each copy came from, and
  the changes waiting for you to keep or undo) can no longer be wiped when
  the app and Claude write them at the same moment.
- Undoing a section Claude removed puts it back where it was, not at the
  end of the CV.
- Every change Claude makes in one go is now there to review, not only the
  first. A change made within a second or two of the last one is caught
  too, on drives that keep time that coarsely.
- One CV saved in another text encoding no longer empties the document list.
- Opening two documents quickly can no longer show one under the other's
  name, where a save would then write it into the wrong file.
- The app no longer jumps to the CV editor when Claude changes the last CV
  you opened while you are elsewhere, and Ctrl+S outside the editor no
  longer saves that CV.
- Letters you type while a save is in flight are kept, and removing your
  photo keeps your unsaved edits.
- A design value with an apostrophe no longer breaks saving.
- Pressing Keep or Undo on the page in full screen no longer folds it away
  as an earlier version.
- The daily backup skips a file it cannot read rather than failing whole.
- Renaming a document by changing only its capitals works on Windows and
  macOS. Two documents with the same name deleted in the same second both
  stay in the trash.
- Claude can attach a cover letter to an application, and an empty status
  is refused rather than turning the application back into a draft.
- A status you move on the job card in the chat shows as yours in the
  history.
- Live previews and theme previews no longer interfere with each other when
  they overlap, and a Chinese, Japanese or Korean font that failed to
  download no longer holds up every render.
- The job search view says when something could not be loaded, and the
  views in the chat show their last few English phrases in French, Spanish
  and Portuguese.

## 0.49.3

- The CV page shows in the chat again. Claude had stopped showing it, and
  you only saw a small thumbnail of the page next to the tool call. CV
  Studio's connector now tells Claude it has views, which Claude needs
  before it shows one. The job search views come back too.
- A full CV page shows in the chat too, with Claude's code execution on. The
  picture of the page that Claude looks at was too large for Claude to keep
  in the conversation, so the page you can edit never appeared. Claude now
  gets that picture in grey, a quarter of the size; your CV, its PDF and the
  page you see keep their colours.
- Claude shows your CV on CV Studio's page whenever you ask to see it, in
  whatever words (the page, the render, the full view), and no longer tries
  a PDF viewer or other tools instead. The page's own button opens it full
  screen.

## 0.49.2

- The CV page in the chat is full size again. In Claude on Windows it kept
  shrinking until it was a small thumbnail beside the answer. Each time the
  page told Claude its size, it left out the scrollbar's width, and Claude
  made the frame that much narrower, again and again. The job views had the
  same problem and are fixed too.

## 0.49.1

- Changing theme no longer takes the icons off your contact line. Whether
  the icons show is now your choice and stays the same from theme to
  theme. Before, picking Timeline, Swiss or another theme whose own default
  is no icons quietly removed them. Turn them on or off under *Design →
  Header → Show icons*.
- The page is clickable again on the Crisp, Ledger and Timeline themes.
  Clicking a block to edit it did nothing on those themes, and the Changes
  tab couldn't number their blocks.

## 0.49.0

- See exactly what a tailored CV changed from your base CV. A new
  **Changes** tab, beside Page, Form and YAML, writes out every difference
  next to the page: a reworded bullet shows the words taken out struck
  through and the words put in underlined, an added or removed entry shows
  whole, and each change has a number that is also on the block it changed
  on the page. Everything not listed is listed too, as the same word for
  word, so nothing is left to guess. **Undo** on any change puts back what
  the base says.
- A CV Claude tailored from your base no longer says only "Claude wrote
  this CV". It is compared with the base, so the bar says what it changed,
  and **See what changed** opens the Changes tab, where you keep or undo
  each change. **Undo all** puts the base's text back; **Delete it** deletes
  the copy.
- When two bullets in a row were rewritten, a review could pair the wrong
  old bullet with the wrong new one. Each removed bullet is now matched with
  the new one that says nearly the same thing, or shown as removed.
- An application's *Changed from the base* lists the same changes as the
  Changes tab, with the same count.

## 0.48.0

- Version history. Every version of every CV, letter and application is
  kept, with when it was made and by whom: you, Claude or another AI
  client, or an editor outside CV Studio. *History* on a CV or a letter, and
  on an application's panel, lists them; pick one to see what it changed,
  or what differs from the file now, and *Restore this version* puts it
  back. A restore is a version of its own, so nothing is lost by it.
- *Settings → Workspace → Recent changes* lists the latest changes across
  the workspace.
- Your own saves of one file within ten minutes are one version, so typing
  doesn't bury the versions that matter. Each change an AI client makes is
  its own.
- A deleted CV or letter keeps its versions and can be brought back from
  them.
- The history is kept beside the backups, outside the workspace, so a
  synced folder never copies it half-written.
- AI clients can read the history (`file_history`) and put a CV or letter
  back as an earlier version when you ask (`restore_version`).
  Applications are restored only in the app.
- New jobs from your morning searches, one card at a time. A scheduled
  task in the Claude desktop app (or another AI client) can hand CV Studio
  the postings it finds each morning. They show as a count on the
  Applications tab and a bar above the list; *Review* opens them as a deck
  of cards. Drag a card right (or press →) to add it to your applications,
  with its posting read from its link and the search's reason in its notes;
  drag it left (←) to pass, and it is not offered again; ↓ leaves it for
  later, and Z takes the last decision back.
- What the searches found is kept in a spreadsheet in your workspace, one
  row a job with the day it was found and what you decided. Any .xlsx or
  .csv a search leaves in that folder is read too, whatever its columns are
  called. *Settings → Job scans* chooses the folder and copies instructions
  for the scheduled task.
- A notification when a search leaves jobs you have not seen, if
  notifications are on.
- AI clients hand the jobs over with `record_job_scan` and read what is
  waiting with `job_scans`.

## 0.47.1

- Claude no longer writes anything about the company from memory in a
  letter: only what the posting, the company's own site or a page it read
  says, and an inferred problem is written as your reading of it.
- In a letter, facts come from your CV and the story around them from you,
  never from Claude.
- Ask for a stronger line than your facts allow and Claude says why,
  writes the strongest version that stays true, and asks for the fact that
  would make the stronger one true.
- Language levels and work authorisation ("EU citizen") appear only as you
  stated them. A CV that says "fluent" keeps the word, and Claude asks for
  your level instead of guessing one. "N years as" counts only the roles
  that were that work.
- One page by default, two from about ten years of experience. If the base
  CV uses a two-column theme, the tailored copy switches to one column and
  Claude says so.
- The starter CV no longer says numbers get read first: no study shows it.
  The two-column themes' note says why one column is the safer choice for
  anything sent through a job portal, without singling out Workday.
- A letter for no company in particular says "the company" in its own
  language.

## 0.47.0

- A CV Claude made in the conversation shows its changes again. After Claude
  creates a tailored CV and then changes it, the page now opens on the
  changed parts with the new words marked, as for any other CV, instead of
  only saying "changed 1 thing". Keep all and Undo all still apply to the
  whole new CV.
- Claude tailors a CV and writes a letter by rules checked against
  research: hiring studies, applicant-tracking documentation, and French
  and Dutch employment law. It keeps job titles, dates and numbers the same
  in every version, puts each of the posting's requirements in a real
  achievement in the posting's own words, and never invents a tool, a
  number or a level. It writes the motivation text the application asks
  for: a letter when there is a place for one, a direct answer when the
  form asks a question. It also lists the form's screening questions for
  you to answer.
- Letters aim for about 250 words, half a page, and the word meter says
  so. A new Dutch letter starts with Dutch writing prompts, and the prompts
  no longer push Claude to put a number in the letter when there is none.

## 0.46.0

- Made for the chat. After Claude changes your CV, the page opens on the
  change: each changed part is a card cut from the page, large enough to read
  in the conversation, with the new words marked and its own Keep and Undo.
  The whole page is one click away under the cards, and clicking a card opens
  it on that part.
- Bigger and sharper in the chat: the page's side margins are cut so the text
  fills the conversation's width, and the pages are rendered at a higher
  resolution, crisp on a high-density screen.
- Claude makes all the edits a request needs, then shows the page once,
  instead of a new page after each step.
- Full screen no longer switches back on by itself after a change: it is for
  looking at the finished page, and it still follows each new render while
  it is open.

## 0.45.2

- The CV is readable in the chat: the page now uses the conversation's whole
  width, with the other pages in a row under it instead of beside it.
- Full screen comes back after a change. Claude Desktop leaves full screen
  when you send a message and shows the new page in the chat; that new page
  now goes back to full screen by itself if you were in full screen on that
  CV in the last few minutes. Leaving full screen with its own button turns
  this off until you go full screen again.

## 0.45.1

- Full screen stays full screen while you ask for changes. With the CV open
  full screen (or pinned), ask Claude for a change and the page updates right
  there, with the change marked: no new copy of the CV opens in the chat
  behind it. If Claude renders it anyway, the full-screen page says "Claude is
  changing it…" and then shows the new page.
- Claude's changes no longer open a page in the chat by themselves, and the
  words no longer appear on a sheet while Claude writes: outside full screen,
  Claude renders the CV as before and the page appears in the chat.
- Rendering a CV or letter costs Claude about half the tokens it did: the
  page image Claude looks at is made at screen resolution instead of print
  resolution. Still sharp enough to read and to spot a stranded heading or a
  half-empty page. The pages you see in the chat are unchanged.

## 0.45.0

- Watch Claude write. When Claude changes a CV or writes a letter, the chat
  shows the words as they come, on paper, with where each one goes; then the
  page, rendered, with the change marked and ready to keep or undo. No
  separate render step is needed to see it.
- Pin the CV beside the chat. Where Claude offers it, the pin button keeps the
  page in a small window while you keep talking, with Keep all and Undo all,
  and it follows every new render of the CV, so you see it change as Claude
  works. Full screen follows new renders too.
- The CV page, the job numbers, the application card and Today speak the
  chat's language: French, Spanish or Brazilian Portuguese when Claude is set
  to one of them, with dates and numbers written that way. Interview times are
  written in that language too. Your CV, postings, names and notes stay as
  they are.

## 0.44.1

- A CV page in a conversation you come back to no longer stays blank with
  "This page could not be loaded". When Claude has not started CV Studio again
  yet, the page says so, keeps trying on its own (and at once when you look at
  the conversation again), and has a Try again button. A page CV Studio no
  longer keeps offers to ask Claude to render the CV again.
- The page view can read its pages back on any connection, so a reconnect
  that has not yet said it shows views no longer leaves it without them.
  Keeping, undoing, editing and moving an application are still refused to a
  client without views.
- A view whose request to CV Studio gets no answer stops waiting after 20
  seconds instead of hanging.

## 0.44.0

- **What needs you today.** Ask Claude what to do today and it shows the
  list, most pressing first: interviews coming up with a countdown and
  *Prepare me for it*, interviews with no outcome yet, offers to decide on,
  follow-ups due and applications that have gone quiet, with *Draft a
  follow-up*. Each opens its application; your numbers are one click away.
- **Safer with Codex, Vibe and Hermes.** The tools CV Studio's views use in
  Claude to save your own edits and status changes are no longer offered
  to clients that do not show those views, so no model there can act as
  you. It also makes every conversation in them a little cheaper.

## 0.43.0

- **The CV page, in the same style as the job numbers.** Your name and the
  application the CV is for, with the company's logo; one line on what the
  page needs ("2 pages, and the last is only 20% full: fitting it on one
  page is a quick win", with the button to do it, or "Fits on one page,
  ready to send"); then the pages, the words an ATS reads, and how full the
  last page is.
- **A little motion where it helps.** The job numbers count up, the funnel
  grows from its stages, every application's dot pops in, and a card's
  progress line fills; a new page rises in. Once, as each arrives, and not
  at all with reduced motion turned on.

## 0.42.3

- Everything in 0.42.2, released together with the start screen's own
  update check: install this one by hand once, and every update after it
  can be installed even if CV Studio cannot start.

## 0.42.2

- **A slow start no longer looks stuck.** The first start after an update can
  take a minute or more on a Mac while macOS checks every file of the new
  version (on Windows, while the virus scanner does). The window used to give
  up waiting after 60 seconds and then spin forever, even once CV Studio was
  ready; it now keeps waiting, says what is happening, and opens by itself.
  If CV Studio really cannot start, the window now says so, with where the
  log is, instead of spinning.
- **An update can always be installed, even when CV Studio will not start.**
  The update check ran inside the app's window, so a version that could not
  get that far could only be fixed by downloading the installer again. The
  start screen now looks for an update itself when a start is slow or fails,
  and installs it with one click.
- On Windows, the copy of the connector made after an update waits until the
  app is open, so it never slows the start.
- The log now records how long each start took, and where the time went.

## 0.42.1

- **The Claude Desktop extension is attached to the release.** 0.42.0's
  build stopped before attaching the `.mcpb` files, on a check of the
  extension that looked for its icon in the wrong place. Everything in
  0.42.0 is in this release too.

## 0.42.0

- **How your job search is going, in the chat.** Ask Claude and it shows your
  numbers: applications sent, reply and interview rates, days to a reply,
  how far applications get, where each one stands, and which sources work.
  Click any number to see the applications behind it, then open one. Claude
  explains what the numbers mean.
- **An application as a card.** Its status and the next thing to do, how
  fast they replied, the history, interviews, people and documents. Move it
  to its next status from the card (it asks you first), or ask Claude to
  draft the follow-up or prepare the interview from there.

## 0.41.0

- **CV Studio in Claude Desktop without the app.** Each release now has a
  Claude Desktop extension (a `.mcpb` file for Mac or Windows): double-click
  it, pick your CV folder, and Claude can tailor, render and check your CVs
  and keep your applications, with the page view and everything else in the
  chat. It updates through Claude Desktop, so an update of the app can never
  cut off a conversation. The app recognises it and will not add a second
  copy.

## 0.40.0

- **See exactly what Claude changed, on the page.** After a change, the page
  opens with Claude's new words highlighted in green and a red stroke where
  words were cut, like tracked changes in a word processor. Switch between
  *Before*, *Changes* and *After* above the page.
- **Changes read word by word.** Clicking a changed part, or opening
  *Review*, now shows the sentence once with the replaced words struck
  through and the new ones in green, instead of the whole block twice.

## 0.39.0

- **Check a CV against the posting, on the page.** When Claude checks a CV
  against an application's posting, the page shows the posting's
  requirements and keywords, each found in your CV or missing. Click a
  found one to see where it is; click a missing one and the box opens on
  your best-fitting job with "Add evidence for …" ready to finish and send.
- **Fix a typo without Claude.** Double-click any part of the page (or
  press Edit) to change its text yourself: a date, a word, a bullet. It is
  saved at once as your edit, and Claude is told so it keeps your wording.
- **Cover letters are clickable.** Each paragraph, and the header, can be
  pointed at, edited, and kept or undone on its own, like a CV's entries.

## 0.38.0

- **Download the PDF from the page in the chat.** A *PDF* button in the bar
  hands you the file Claude just rendered, ready to send with the
  application, where Claude supports it.
- **Earlier renders fold away.** Rendering a CV again shrinks the earlier
  page in the conversation to one line, *Earlier version · 2 changes since*,
  so the chat no longer turns into a long scroll of pages. Click it to look
  at it again.
- **The page shows for long CVs too.** A CV of three pages or more could
  show only "Rendered … The tool's structured result was too large to
  return" instead of the page: the pages went in the part of the result
  Claude caps. They now load one by one as images, the page you see first,
  and up to twelve pages show instead of six.

## 0.37.2

- **The page sits in the conversation like part of it.** No frame or
  background of its own: it takes Claude's colours, fonts and text sizes,
  in light and dark, and only the page itself is white. The bar, the
  "what changed" line and the buttons are plain text on the chat.

## 0.37.1

- **Keep or undo Claude's changes right on the page.** Every change Claude
  made to a CV and you have not looked at yet is marked on the page. Click
  one and its box shows what went and what came (the old line struck
  through, the new one in green) with **Undo** and **Keep**; **Review**
  lists them all, removed entries included, and **Keep all** and **Undo
  all** settle the lot. It happens at once, with no message and nothing for
  Claude to do: the page is drawn again as it now is, and Claude is told
  what you undid so it does not put it back. These are the same changes the
  app's review shows, so they wait there too, across restarts.
- **See what a change changed.** When Claude renders a CV again after a
  change, the page says what changed since the last render ("2 parts
  changed", anything removed, a new design), marks those parts in the margin
  and in the outline, and opens on the first page they touch. *Before* and
  *After* switch between the page as it was and as it is.
- **Your name at the top**, with the headline, instead of a file name.
- **Suggestions that fit what you clicked**: *Quantify the impact* and
  *Keep the 3 best bullets* on a job, *Match the posting's keywords* on
  skills, *Tailor it to the posting* on the summary, *Move it up* on a whole
  section.
- **Fit on 1 page, in one click**, right where the page says the last page
  is mostly empty.
- **A quieter page**: a mark in the margin shows what you point at instead
  of a box over the text, the change box lines up with the block, and pages
  change with a short fade.
- **The page in the chat, redesigned.** The bar over the page says how it
  lays out: pages, words, and whether it fits on one page, or warns when the
  last page is mostly empty. Several pages sit side by side as thumbnails.
  Clicking a block opens a box right beside it rather than under the page;
  Enter sends, Esc closes, and it says when your change is in the chat.
  Full screen fits the page to the window with an outline of every block
  beside it. It takes Claude's own colours and type, in light and dark, and
  a first visit says what the page is for.
- **The message a click puts in the chat reads like you typed it:** "Experience
  · Ateme Inc. — Make it stronger", nothing more. Where the block is in the
  file, and to render again after, go to Claude out of sight. And text from
  the CV (a company name, a heading) reaches Claude only as one short plain
  line, so a CV built from an imported PDF or a posting cannot slip a line of
  instructions in. Claude still asks you before sending anything a page puts
  in your message.

## 0.37.0

- **Updating CV Studio no longer disconnects Claude.** On Windows the
  installer closes the app's background program before replacing it, and
  the connector Claude Desktop runs was the same program, so every update
  cut Claude off until it was restarted. The connector now runs from a copy
  of its own for each version, which an update never touches. After an
  update the app points Claude, ChatGPT/Codex, Hermes and Vibe at the new
  copy (each picks it up the next time it starts) and deletes old copies
  once nothing is running them.
- **The skills come with the app, and go in in one step.** Applying from a
  job link, catching the tracker up from your inbox and preparing an
  interview used to need copying folders or uploading a zip per skill. Now:
  - **Claude Desktop** takes them as one plugin. Customize → Plugins → Add →
    Add marketplace, enter `MaxFoxZebra/supreme-engine`, and new versions
    arrive on their own; or Upload plugin with the single file Settings → AI
    clients makes. If you uploaded CV Studio skills one by one before,
    remove those: the plugin replaces them.
  - **Codex, Mistral Vibe and Hermes** get them in their skills folder when
    you press Connect, and an update of the app updates them. A folder of the
    same name you made yourself is never touched.
  - **Claude Code**: `/plugin marketplace add MaxFoxZebra/supreme-engine`.
- **The skills are also offered as prompts**, so a client without skills
  still has them: in Claude Desktop, *Apply to a job*, *Catch up from my
  inbox* and *Prepare an interview* are under the **+** menu.
- **Your CV, in the conversation.** In Claude, rendering a CV now shows the
  page itself inside the chat, every page of it. Click a block (the summary,
  a job, a degree) and say what should change there, or pick *Make it
  shorter*, *Make it stronger*, *Match the posting more closely* or *Remove
  it*: it goes to Claude as your message, naming exactly which block you
  mean, and the new page appears when Claude has made the change. Typing
  "make this shorter" in the chat works too, once a block is selected.
  Clients without this keep the image they had.
- **Clients know what each tool does.** Every tool has a readable title and
  says whether it only reads, can overwrite something, or reaches a website,
  so a client can let the read-only ones through and keep asking about the
  ones that rewrite a file. The connector shows the app's icon.

## 0.36.0

- **Applications are files now, one each, so a workspace can follow you to
  another computer.** Each application is a YAML file in the workspace's
  `tracker/` folder, readable and editable in any editor, the way CVs
  already were. A workspace in a synced folder (OneDrive, Dropbox, iCloud
  Drive, Syncthing) now works on two computers: before, every application
  was in one database file, and a sync client copying it mid-write or from
  both computers could lose the whole tracker. Now the worst a sync clash
  can do is keep two copies of one application, and the app shows the newer.
  An edit made outside the app shows up within a couple of seconds.
- **Moving over is automatic.** The first launch writes your applications
  and the trash out of `applications.db` into files and puts the database in
  `.trash`. A second computer that opens the synced workspace with its old
  database still there does not bring back what you deleted or put an old
  status over a new one. A backup from before restores as it always did.
- **Still quick with hundreds of applications.** What was read is kept in an
  index beside the backups, outside the workspace, and only files that
  changed are read again. Deleting it loses nothing.
- **An AI client cannot write an application's file directly.** It changes
  applications through the tracking tools, which keep the status history and
  cannot erase your notes, as before.

## 0.35.0

- **The CV editor no longer loses your place after a save.** Saving (Ctrl+S
  or Render) rebuilt the form and the block editor, and so did the poll a
  moment later that picks up the new change marks: the field you were typing
  in was replaced, the caret went to nowhere, the next keystrokes were lost,
  and the arrow keys walked to another entry instead of moving the caret.
  The field, its selection and every pane's scroll now survive both, and
  the page keeps its scroll while it re-renders instead of blinking to a
  blank sheet.
- **Tests for the editors under real typing.** Keys and clicks sent the way a
  keyboard and mouse send them, in the cover letter and in the CV editor's
  Page, Form and YAML tabs, through autosave, the live preview, saves and
  polls: the caret stays in its field and paragraph, panes stay put, bold,
  italic, strikethrough and code keep the selection, what you type lands
  where you typed it, and undo works after a save. They run on every push.

## 0.34.0

- **Cover letters are full Markdown, and all of it prints.** Headings in
  three sizes, bullet and numbered lists nested as deep as you like, quotes,
  horizontal rules, code blocks and tables, and inside a line bold, italic,
  strikethrough, code and links, with a line break wherever you want one.
  The page, the PDF, Word and plain text are written from the same reading of
  the letter, so what you see is what goes out.
- **A fuller toolbar**: a style menu (paragraph, headings, quote, code
  block), strikethrough, inline code, numbered lists, a rule and a table.
  Tab nests a list item and walks a table's cells, adding a row after the
  last. Markdown also works as you type: `# ` to `### `, `- `, `1. `, `> `,
  and three backticks or `---` then Enter.
- Your AI client is told it can use all of it, and to keep most letters to
  paragraphs.

## 0.33.0

- **Cover letters have a proper toolbar.** Above the page, always in view:
  undo and redo, bold, italic, a link and a bullet list, each showing when
  the text under the caret already has it. A link with nothing selected is
  written as its own address; on an existing link it can be changed or
  removed. Only what the PDF, Word and plain-text exports print is offered,
  so nothing you format goes missing on the page.
- **Find and replace in a letter** (Ctrl+F, ⌘F on a Mac). Every match is
  marked on the page with a count beside the search, Enter and Shift+Enter
  step through them, and Replace or Replace all change them one undo step
  at a time. It finds a phrase even when part of it is bold.
- New shortcuts in a letter: Ctrl+Shift+8 for a bullet list, Ctrl+Y to redo
  on Windows and Linux.
- **See exactly what your AI client changed, and take back what you do not
  want.** A CV or letter an AI client wrote carries a **Review** badge on
  every list that shows it, and a bar over it naming the client and how long
  ago. **Review changes** shows every change since you last looked, as the
  words it took out, struck through, and the words it put in, underlined. On
  a letter the changes are marked on the page itself, numbered, with a card
  for each beside it; on a CV each changed entry is shown field by field, its
  bullets as added, removed and reworded. **Keep** or **Undo** each one, or
  all at once. Undo puts back only what that change touched, and the rest of
  what the model wrote stays. A letter it created can be kept or deleted.
- **A letter's letterhead and signature are editable on the page.** Name,
  headline, contact line and signature can be changed for one letter, for a
  company that should see a different headline, without touching the CV.
  **Use the CV's** puts them back. The PDF, Word and plain-text exports all
  follow.
- **Interviews without a date get their prep.** An interview round added
  before it is scheduled now shows the full prep card (questions to rehearse,
  stories, questions to ask), with **Set the date** where the countdown goes.
- **Setting an interview's date saves at once.** The day and the time are two
  fields now: before, one field held both and saved nothing until both were
  filled, and said nothing about it. A day on its own saves at 10:00 until you
  give a time, and "✓ Saved" says so each time.
- **Date format and clock in Settings › Language & region.** Day first
  (30/09/2026), month first (09/30/2026) or year first (2026-09-30), and a
  24- or 12-hour clock. Every date and time field is typed in the format you
  chose, whatever your computer's language, with the calendar a click away,
  and interview times everywhere follow the clock.

### Fixed after a usability review

- **Back and forward work.** Every screen, application and document has an
  address, so the window's back and forward, a mouse's side buttons and
  Alt+← / Alt+→ go where you have been, and a reload comes back to the same
  place. Leaving a CV with unsaved edits asks first.
- **The app's own dialogs** replace the browser's: they say which choice is
  the dangerous one, and leaving a CV with unsaved edits offers **Save and
  continue** beside Keep editing and Discard. Adding a link, naming where you
  found a job and the posting's link are asked in the same style, with the
  mistake said beside the field.
- **Documents can be searched, filtered and sorted**: by words in the name,
  company or role, CVs or letters only, and newest first, by name or by
  company. The sort is remembered.
- **One count, one set of words.** Calendar and Applications both count
  interviews "in the next 7 days", so they agree; sending an application is
  "Sent" everywhere (the list's date column, the funnel, follow-up lines),
  and "Awaiting reply" is the status while you wait.
- **The new-application form asks for two things.** Company and role, the
  link and the status; the rest is under More details. Missing or wrong
  fields are said beside them, and adding a role you already have at that
  company says so, with a link to the one there.
- **A new letter's writing prompts look like prompts**: grey, labelled, and
  selected by one click so what you type replaces them. They are not counted
  as words, and are never printed or exported.
- **Escape goes back one step, never two.** Closing a sheet, Settings or a
  dialog with Esc no longer also closes the application behind it, and Esc
  in the CV editor lands on the application it was written for. In a letter,
  Esc goes back too.
- **Cover letters save themselves** a moment after you stop typing, and when
  you leave them. Before, a letter left with unsaved words lost them, while
  the status bar said "all saved"; it now says "saving…" and "saved".
- **A page that does not lay out says why, in words**, with **Try again**
  and **Edit in Form**, and the technical log under "Show details". Thumbnails
  of it no longer say "Rendering…" forever, Design says it is not laid out,
  and the disabled Export PDF says why it is disabled.
- **Changes an AI client made are flagged where you work**: a Review badge on
  the application's row, and "Review what Claude changed" in Next actions,
  which opens straight into the review.
- **Exporting no longer marks an application as applied unless you tick
  it**, and it warns first when the letter still has its writing prompts, the
  CV does not render, or an AI client's changes are unreviewed.
- **Adding an interview date keeps your place**: the round you are editing
  stays in view as the prep card appears, the move to Interviewing is
  announced with Undo, and the list no longer reorders under an open
  application. Readiness counts only what there is to prepare with, so a new
  application reads 0%, not 50%, and the card says what its questions were
  made from.
- **Next actions do what they say.** Write follow-up and Reply to the offer
  always open the draft, asking for an address when the application has
  none; Mark ghosted, Accepted, Declined and removing a round can be undone.
- **The 12-hour clock applies everywhere**, including the Interviews list,
  and the round's time field is no longer clipped. Date format and Clock sit
  at the top of Language & region.
- **Narrow windows**: the title bar keeps the Settings gear on screen, and
  onboarding stacks instead of crushing its right-hand column.
- **The CV editor's outline comes first** in the left rail, with the other
  documents below it in their own scroll.
- Smaller: find and replace in a letter covers the letterhead, subject and
  signature; "Letterhead from" tells a CV's languages apart; review cards
  show where a paragraph changed, and keep a space between the words taken
  out and put in; Keep and Undo read the same way everywhere; the
  follow-up date field looks like the others; the base-CV thumbnail's label
  no longer runs under its tag; "Saved views" is "Views"; form fields in the
  CV editor are named for screen readers.

## 0.32.0

- **The top of Funnel is now a funnel.** Under Sent, Heard back,
  Interviewed, Offers and Accepted, a ribbon in the chart's own colours
  narrows stage by stage to what reached each one, over a track the height
  of what you sent, so what fell away is the gap you can see. The rate of
  each step sits on the neck between two stages, and the weakest one is
  marked. With only a few applications behind a step it reads "0/2
  replied" rather than a percentage, and a stage nobody has reached yet
  stays grey.

## 0.31.0

- **Duo, a two-column theme** after Enhancv's Double Column: Crisp's type,
  with your summary, skills, education, languages and the other short
  sections in a column on the right. Marked ATS ~, as two columns are:
  its tile and badge say when it is the right choice (a referral, an email
  to a hiring manager, a small company) and when to pick a one-column
  theme instead (a big company's job portal, Workday above all).
- **Sidebar is back in Design.** A two-column page now carries a right-hand
  column longer than the page: what does not fit beside page one continues
  in the main column, in order, instead of running off the page.
- **Save to CV Studio reads postings the page does not hand over.** Some
  job boards (Greenhouse's new pages among them) draw the posting with
  script and describe nothing a bookmark can read, so the job was saved
  with no posting. When the page gives little or nothing, the window now
  reads the posting from the board's own record at that link: the title,
  company, place and text exactly as published. On a job you already saved
  without its posting, click the bookmark again on its page to add it.
- **Every colour in Design paints what it names.** In Crisp, Section titles
  now colours the titles and their rule, and the accent on companies follows
  Headline. In the other themes, Headline is no longer overridden by the
  section title colour.

## 0.30.0

- **Three themes after templates people already trust**, first in Design,
  all one column and read in order by every ATS reader we test:
  - **Vivid**, after Awesome-CV: your first name light and your last name
    bold, section titles whose first letters take the accent before a grey
    rule, each job's place in the accent and its dates in grey on the right,
    skills in two neat columns.
  - **Swiss**, after the Google Docs template: a Raleway name, orange
    section titles, "Company — Role" with the dates and place in small
    capitals beneath.
  - **Crisp**, after Enhancv's single column: section titles in capitals
    over a heavy rule, each role in bold with its company in the accent,
    then the dates and place with small calendar and pin pictures.
  Aurora, Editorial, Timeline, Studio and Ledger follow them in the picker.
- Switching theme no longer turns contact icons off: they are pictures, not
  text, in every theme, so each theme keeps its own choice.

## 0.29.0

- **Five themes of CV Studio's own**, first in Design:
  - **Aurora**: your name on a band that turns from the accent into a
    neighbouring hue, with section titles as tinted labels.
  - **Editorial**: a large book-face name, the headline in italics, a slim
    accent stripe down the edge, section titles in small capitals.
  - **Timeline**: your jobs and schooling hang from a line down the side,
    a dot for each.
  - **Studio**: your name, headline and contact line on a band of colour
    across the top, section titles over an accent rule.
  - **Ledger**: a rail carries the section titles and each job's dates and
    place, the content runs beside it. Marked ATS ~: some readers take the
    rail as a column of its own.
  Each is RenderCV's classic theme underneath, so every Design setting and
  colour works on it; nothing is copied into your CV Studio folder. All of
  them take a photo, flow onto as many pages as the CV needs, and mirror for
  right-to-left languages. The text on a band and the section titles pick
  dark or light by contrast, so a pale accent stays readable. A sixth,
  Sidebar, waits until its column carries onto later pages.
- **Contact icons that an ATS does not read.** Turning icons on (Design >
  Header) now draws them as small pictures in the header's colour. RenderCV's
  own icons are characters of an icon font, which an ATS reads as junk in
  front of your email and phone; these leave only the text. Off by default.

## 0.28.0

- **Import from Reactive Resume and JSON Resume.** A `.json` export from
  Reactive Resume (rxresu.me) or a JSON Resume file comes across field by
  field, in Setup and under Documents > Import: contact details and profiles,
  summary, jobs with their bullet points, education, skills with their
  keywords, languages, certifications, projects and interests. Hidden items
  stay out; the photo stays on their site, and the import says so.
- **Years print as years.** An imported date with only a year (2013–2018)
  printed as "Jan 2013 – Jan 2018"; every import now writes it the way
  RenderCV prints it as the year.
- **A phone number RenderCV does not recognise is kept.** One with its
  country code that the numbering plan does not know yet is shown in the
  header as text instead of being dropped.

## 0.27.0

- **Postings read from the job board itself.** An AI client adding an
  application from a link now gets the title and the full text from the board
  that published it (Lever, Greenhouse, Ashby, SmartRecruiters, or the job a
  page describes for search engines), read on your computer, instead of a
  summary of the page, which could name the job wrongly. A new MCP tool,
  `read_posting`, does the same on its own.
- **A wrong title can be put right.** When an application's title does not
  match its posting, an AI client can correct it to the posting's own title,
  and only to that. Save to CV Studio does the same on a job you already
  track: it offers to rename it to the title on the page.
- **Adding a job starts the application.** An AI client adding a job now
  goes on to tailor a CV to it and write a cover letter, both attached, unless
  you said only to track it. A new skill, `skills/cv-studio-apply`, walks it
  through: the posting read exactly, the base CV in the posting's language,
  tailored without adding experience, rendered and ATS-checked, then the
  letter.
- **A summary is not a posting.** A posting saved with fewer than 150 words
  comes back to the AI client flagged as a likely summary, with what to do
  instead, so it does not tailor against it.

## 0.26.0

Interview prep.

- **Prepare for the next round, on the application.** Once a round is
  booked, the application opens on a prep card (dark in dark mode, warm
  paper in light): the round, who, when in both time zones and a countdown;
  a readiness ring made of questions rehearsed, stories with proof,
  questions to ask and the CV you sent re-read; what the posting asks for,
  each next to the line of your CV that shows it, with the ones nothing
  proves in red and "Write the story →"; and the likely questions as a deck.
- **Rehearse**, full screen: one question at a time, where it comes from
  (the posting's line or the CV line they will test), a two-minute timer to
  answer out loud, your notes hidden until you have answered. Needs work (←)
  or I've got it (→); the ones that need work come back first next time.
- **Made here, better with an AI client.** Without one, the questions come
  from the posting's requirement lines, the claims with numbers on the CV
  you sent and the kind of round, in the application's language, and the
  stories match the posting to your CV by its words and names. With one,
  two new MCP tools, get_interview_prep and save_interview_prep, let it
  write better questions, stories and asks; your notes and rehearsal marks
  stay on any question it asks again, and your own questions are kept.
- See all questions (with your answer notes) and the questions to ask, both
  editable, and your own added.
- The round's row under Interviews says how ready you are ("Prep: 60%
  ready"), and **Print a sheet** gives one page for the day: when and with
  whom, the questions with your notes (or room to write), what backs each
  ask of the posting, and the questions to ask.
- **Documents by name, not file name.** A document written for an
  application reads "CV · Monzo" or "Letter · iFood", the others as words
  ("My CV"), in Documents, the editor's list and every picker; the file name
  stays in the tooltip and the editor's path.
- **Found on, picked.** New application offers the same list of job boards,
  with their marks, as the application itself, instead of a text box. A long
  board name shortens where room is short (Welcome to the Jungle is WTTJ).
- **The CV they have.** A CV whose application was sent says so beside the
  application ("sent 8 Sept"), and the first edit to it says the company has
  the version you sent: your edits change your copy, not theirs.
- **The AI client does the real prep.** A new skill,
  `skills/cv-studio-interview-prep`, walks it through a round: the posting,
  the CV that was sent, the company, then questions, strict stories (a gap
  said plainly beats a stretch) and asks, saved for you to rehearse. The
  MCP server's own instructions carry the same rule for clients without the
  skill. With a client connected, the card says the questions it shows come
  from the posting alone and gives the words to ask for the real ones.
- **A theme and its colour in one click.** Each theme tile in Design has
  colours under it: the theme's own, navy, teal, burgundy and graphite, and
  a wheel that opens Colors for any other. A colour sets the name, headline,
  contact line, section titles and links together. Each tile also says what
  the theme usually suits ("Finance, law, consulting"), and Engineering
  Resumes is called Compact.
- **Every theme stays readable by an ATS.** Switching theme keeps contact
  details as text without icons, links written out, dates without time
  spans, text aligned left and no top note or footer, unless the CV already
  says otherwise; the tiles carry an ATS ✓ that says so.

## 0.25.0

Seven rounds of review, applied: what to do next, interview rounds, and a CV
that follows the application from draft to interview.

- **Next actions** replaces Next up on the applications list: one row per
  thing to do, most urgent first, each with its button. An interview coming
  (*Prepare*), a follow-up late (*Write follow-up*, drafted to the person you
  last wrote to), an offer to answer (*Reply to the offer*), a thank-you the
  day after an interview, an interview with no outcome yet, a draft left
  for days. Beside it, this week, with three counts: interviews this week,
  sent this week, waiting on a reply.
- **Interview rounds.** An application keeps its interviews as rounds (a
  screen, a technical round, team fit, a final), each with its time and zone,
  who you meet, and whether you passed. The next one is open to edit on the
  application; a round you did not pass offers to mark the application
  Rejected after interview. The next undecided round is still the one
  interview time the calendar, reminders and AI clients read, and setting
  that time (from the calendar or your AI client) moves the round. Rounds
  are in the CSV export.
- **Words split across lines.** Justified CVs hyphenate long words at the
  end of a line, so an ATS reads "Post-" and "greSQL" and a keyword search
  misses both. The ATS check now says so, with a Fix that keeps the text
  justified without hyphenation.
- **New CVs are ATS-safe from the start.** The starter CV (and the sample)
  print contact details as plain text instead of icon glyphs, the full
  LinkedIn and GitHub links instead of usernames, and the phone with its
  country code (+33 6 12 34 56 78, not 06 12 34 56 78), and they never
  split a word across lines. The ATS check has nothing to flag on them;
  Design turns any of it back.
- **Round five of the review:**
  - "Interviews in 7 days" counts the same way everywhere (today and the
    next seven days), so the sidebar and the week's count agree.
  - Next actions puts an interview in the next three days first; an offer
    left more than a month asks whether you took it, with *Accepted* and
    *Declined by me* buttons.
  - An application in interviews with no round booked shows "Book the next
    round" as its next step; the email sheet leaves the follow-up date alone
    when an interview is booked.
  - The month says what ended ("1 rejected, 1 ghosted"); the funnel chart
    fits the window, so every final stage is in view.
  - The base CV no longer offers to be linked to an application; Settings'
    Done is filled like Design's; the interview times on Journeys are calm
    in dark mode; French names the hiring manager "Manager du poste".
- **Round six of the review:**
  - An offer more than a month old reads "Accepted or declined?" in the
    table too, and sits with the other offers in Next actions.
  - An application silent for six weeks asks *Follow up or let it go*, with
    *Mark ghosted* beside *Write follow-up*.
  - With a round booked, the email to write is *Confirm the interview*
    (date, time and zone filled in), in all four languages.
  - Funnel: one base for every share (of sent, in the chips and on hover;
    none on drafts); a step with fewer than ten behind it is greyed "too
    few to say" and never called the lowest.
  - Search: "Show all N in Applications" opens the table with the same
    words; the table search now matches word by word, accents aside.
  - The calendar tells two applications at one company apart with a word
    of the role; "Company → Interviewing"; the clocks say they show the
    interview's time; the month heatmap counts interviews double and
    rejections not at all.
  - A letter whose application was sent is dated the day it was sent, not
    the day it is exported. The editor's word count is the ATS check's.
  - Saving from the browser drops "(H/F)", "m/w/d" and the like from the
    role. The saved view is "Open, no letter" and counts open applications.
  - Sample: offers come after the final round and are answered within a
    fortnight; interviews fall on weekdays. Smaller: rounds sum without a
    total, "Last email 16 Sept", the API example's line break, no "Check
    now" outside the desktop app, French wording.
- **Round seven of the review:**
  - The applications table sorts by any column; by default what needs you
    first (offers, late follow-ups, interviews coming, follow-ups coming,
    rounds to book), with an arrow on the column in use.
  - The calendar keeps the rounds already held, muted, where they happened;
    two in the same hour sit side by side in the week. The week's all-day
    row shows offers, moves to interviews and what was sent or ended. The
    month heatmap marks interviews in the days of the next month too.
  - "Reply to offer · 3 d ago" says it counts since the offer, and turns red
    only after five days.
  - New CVs and the sample leave out "4 years 7 months" under each date;
    the outline names a paragraph by its first sentence.
  - The base CV card fits above the status bar on a shorter window.
  - French: interview rounds are "étapes"; "Marquer sans nouvelles" matches
    the status it sets; "19 sem. de silence".
- **Polish after the review:**
  - The status bar says something on every screen: applications and how
    many are open on the funnel and calendar, saved or not in a letter.
  - Calendar month: follow-ups read "↩ Company", a move to interviews
    "Company · invited", with the full line on hover; a crowded day shows
    two and a count, so its sent and ended line stays in view.
  - The funnel's stage list shows its stage colour again, aligned with the
    other lists. The dark heatmap's quiet days stand apart from the card.
  - The ATS check's "What it reads" joins the PDF's lines into paragraphs.
  - Next actions lets a long role take a second line; the table's next
    step may wrap rather than cut. The base CV tag no longer covers the
    name on the page. French: the Journeys axis leaves room for
    "Aujourd'hui".
  - Sample letters match the CV (four years at Northwind).
- **The CV follows the application:** tailoring is for drafts. Once an
  application is sent, its CV is "the CV you sent": the application page
  asks which one it was (a picker, not "Tailor a CV"), the table shows a
  dash instead of "Not tailored", and interview time says "Re-read the CV
  you sent" in the calendar instead of asking for a new one. The prompt to
  tailor a CV before an interview is gone. In the sample, every application
  that reached an interview has the CV it was sent with.
- **Round four of the review:**
  - The email a person's row suggests fits the moment: a thank-you after a
    round in the last two days (to whoever was in it), a plain follow-up
    while the next round is booked, a question about next steps only when
    nothing is.
  - Reminders are offered, once, the first time you give an interview a time.
  - "Overdue" everywhere for a follow-up past its date; the calendar's
    overdue count opens those applications; the week's interview count uses
    the same seven days as the sidebar.
  - The list's next step for an offer is short enough to read ("Reply to
    offer · 78 d"); the funnel's shares past the first split are of what was
    sent, as in the steps above it; "Offer pending" beside "Offers".
  - The sample CV is left-aligned, with no wide gaps between words.
- **Round three of the review:**
  - An interview this week with no tailored CV says so on the application,
    with *Tailor a CV*; the calendar's checklist offers the same.
  - An offer's next step in the list is to answer it; the offer email
    template only shows on an offer.
  - The interview round editor stacks its fields, so dates and French labels
    are no longer cut off.
  - Sheets float below the top bar like Settings and search; in dark mode the
    page behind them goes further back.
  - Search names a document by its application ("CV · Qwant (FR)") and shows
    the matching line without its YAML key.
  - AI client marks in the top bar are dimmed until connected; the calendar's
    Prepare is the orange primary like everywhere else.
- **Round two of the review:**
  - The applications table shows the *next step* (the interview coming, or
    the follow-up, late in red) instead of a follow-up column of dashes.
  - An offer reply goes to the hiring manager or recruiter, never the person
    who referred you; their row offers a follow-up instead.
  - Save to CV Studio warns when it caught only a few dozen words of the
    posting, instead of ticking it off.
  - The editor's Save is only orange when there is something to save.
  - An offer left unanswered for over a week turns red in Next actions;
    the week's counts show the follow-ups due this week; Fit shows its value
    (3/5); "Interview soon" says its seven days; "Declined" says "by me".
  - Calendar: one interview mark everywhere, clearer busy steps in the dark,
    Coming up lists only what is ahead, month chips name the company (the
    role is in the tooltip), and the "ended" count says which ones ended.
  - Search describes a document by the application it is for; the funnel's
    root stage no longer opens a list of everything; late is a clearer red
    in dark mode; the Momentum card says it counts applications that reached
    interview.
- **A second, harsher review of every screen**, asking of each number and
  block whether it helps the search:
  - Offer is green everywhere (it was ochre in the list and green on the
    funnel), and in dark mode Rejected no longer looks like Interviewing.
  - One vocabulary: the funnel and calendar use the status names ("Offer",
    "Interviewing", "Awaiting reply") instead of "Deciding", "live",
    "Waiting" or "closed"; "No reply" says it means two weeks.
  - The email draft fits the application: an offer gets a reply asking for
    the details in writing and a deadline, an interview a few days old a
    thank-you, an older one a question about next steps. It shows the
    address it goes to, and a follow-up moved a week never lands on a
    weekend.
  - The CV editor's button says Save (it saved all along), and the status
    bar says "all saved" or "unsaved changes" instead of render times.
  - Less noise: no seconds on the calendar countdown, no database file name
    or long paths in the status bar, no "1pp" on every document (a page count
    shows only past one page), no setting counts in Design, a link icon
    instead of an unexplained dot on linked documents, CV + letter in the
    list instead of file names, and "3 drafts not sent yet" on the funnel
    instead of a share of everything tracked.
  - New application asks for the location, and suggests the same places as
    Found on; New document starts from your base CV; the cover letter says
    when it is short; Settings exports CSV as well as JSON; the search
    shortcuts lead to follow-ups due.
  - Journeys keeps today in the middle, so labels no longer sit on the
    Today line; calendar entries name the role when a company has two
    applications; French says Londres, Adéquation and Déclinée par moi.
- **A last look over the whole app:** the letter editor shows the date a
  sent letter will carry ("Sent date"), as the export prints it; the posting
  card lets a long "Open on …" button wrap under its title; the ATS check's
  "What it reads" drops the PDF's double spaces.

## 0.24.0

A polish and safety release on the way to 1.0.

- **Other websites cannot reach CV Studio through your browser.** The app
  answers only on your own machine, but a page you had open elsewhere could
  still send it requests, and since 0.23.0 knew where to find it: the Save
  to CV Studio button's address is fixed. Requests that do not name this
  machine (a site pointing its own domain at it) and writes from any page
  that is not CV Studio's own are now refused. Scripts and your AI client
  work as before.
- **A polish pass over every screen**, after a review of each one:
  - Nothing that matters is cut off any more: the next interview, the
    overdue follow-ups (their "Show them" link was hidden in French), the
    editor's title, a person's last contact, the longer statuses.
  - The editor always sits under Documents, and under Applications only
    when the document was written for one; its title is the document's name.
  - The application panel: the interview time and notes look like the other
    fields, empty CV and letter slots are short cards, the Fit bars read
    clearly and the source shows its own icon.
  - The ATS check stays inside the window, with its buttons at the bottom.
  - The funnel's highlighted step says what it is ("to offer · lowest
    step"), not "biggest drop" beside the share that got through.
  - Search counts agree ("6 of 22 shown").
  - In French a job posting is an "annonce", no longer an "offre" like a job
    offer (Spanish: "anuncio"); decimals take a comma; a few awkward phrases
    are rewritten.
  - The Save to CV Studio window uses the app's font and fields, in the same
    order as New application, and is as tall as what it shows.
  - Smaller: the countdown no longer ticks seconds, long YAML lines wrap,
    New document says what it will make, every checkbox takes the accent,
    and in dark mode logos and floating panels keep a visible edge.
- **Save to CV Studio reads Indeed, LinkedIn and Glassdoor**, including
  their search pages: it takes the job you have selected in the side panel
  (its role, company, place and full description) and links to that job,
  not to the search. Its name now starts with 💼, since a browser gives a
  bookmark of this kind no icon. Drag the button from Settings › Browser to
  your bookmarks bar again to get both.
- **The sample data has people**: recruiters, hiring managers, interviewers
  and whoever referred you, on most applications that got that far.
- **Hybrid, Remote and On-site** on a posting's tag are translated.
- **A log, for when something goes wrong.** The desktop app now keeps what
  the renderer notes while running, errors with their details included, in a
  small file beside your settings (never over a megabyte). Settings › About
  › Open the log folder finds it, to attach to a report.
- **The CSV export includes people**, as "Name (Role) <email>" in one column.
- **The README** describes search, People, Export both, the browser button,
  backups and the trash.

## 0.23.0

- **Search everything, from anywhere.** Ctrl K (⌘K on a Mac), or the
  magnifier in the top bar. Before you type it offers what you opened last
  and the places you go most; as you type it finds applications by company
  and role, documents by name and by what is written in them, and the words
  inside postings and notes, each with the match highlighted. Arrows and
  Enter to open, and a place like Settings › Notifications is a few letters
  away. Accents and capitals do not matter. A search field in the top bar
  opens it too.
- **The CV and the letter as one file.** Export both… on an application
  gives one PDF, the CV then the letter, for forms that take a single file,
  or a zip of separate files (with the posting, if you like). It is named
  for you, the company and the role, is rendered from what is saved, and
  can mark a draft as applied today.
- **Save a job from your browser.** Settings › Browser has a Save to CV
  Studio button to drag to your bookmarks bar. On a job page it opens a
  small CV Studio window with the role, the company, the place, the salary
  and the posting (headings and lists kept) read from the page; you check
  them and save. On a page that does not describe its job, it takes the text
  you selected. A link you already track offers to save the posting to that
  application instead of a duplicate. Everything goes straight to the app on
  your computer, which has to be running (the tray is enough).
- **People, and what to write them.** Each application has a People card:
  the recruiter, the hiring manager, whoever referred you, with their email
  and when you last wrote. A follow-up, a thank-you after an interview or a
  question about next steps is drafted from the application, in its
  language, and opens in your own mail app; sending a follow-up can move the
  reminder a week on. Your AI client can add people from an email thread
  (save_person). The single Contact field becomes the first person.
- **Smaller fixes.** The fields under "Company, role and the rest" are
  announced by their labels; the words of your CV in "Changed from the
  base" are no longer run through the translator; the change count there is
  translated; the selected row in the narrowed list is readable in dark
  mode.

## 0.22.0

- **The editor no longer freezes in French, Spanish or Portuguese.** In
  0.20.0 and 0.21.0, opening a CV with the app in one of those languages
  could lock the window: the translator kept rewriting a page count ("1
  page") back and forth. Fixed.
- **Quick with hundreds of applications.** With 500 in the list, the
  calendar opened in over 200 ms and opening, closing or searching took
  100 to 220; all of it now takes under 70. Dates are formatted by
  formatters made once instead of thousands of times, choosing an
  application no longer rebuilds the whole table, and rows off screen are
  laid out only when you scroll to them.
- **Easier to read, and to use without a mouse.** Coloured text (the
  calendar's chips, overdue follow-ups, offers, the funnel's tooltip, the
  Next up seconds) now meets the WCAG AA contrast bar in light and dark
  mode. Pressing Tab reaches every control, including
  the rows of the calendar's journeys, and always shows where you are;
  Enter and Space work on anything that acts as a button. Settings are
  announced by their titles to a screen reader, the mini month says how
  much is planned each day, and the Next up countdown reads as one time.
  With notifications off, their settings can no longer be changed from the
  keyboard either.
- **Every screen in your language.** The last English left on the French,
  Spanish and Portuguese screens is translated: the assistant's status,
  the letterhead note, the funnel, the application's documents and more,
  and the messages that say what went wrong: a failed import, a render
  error's hint, a name already taken. A phrase with two plurals in it now
  agrees in both words ("2 choses prévues", not "2 choses prévue(s)").
  Date fields now show dates the way your language writes them, whatever
  language the system itself is in.

- **Backups, every day.** CV Studio zips your workspace once a day into its
  own data folder (not the workspace, which you may sync elsewhere) and keeps
  the last fourteen: the CVs, letters, applications, the photo and the logos,
  with the database copied consistently even mid-write. Settings › Workspace
  has *Back up now* and *Restore…*, and a restore backs up what is there
  first, so it can be undone the same way.
- **Nothing is lost to a click.** Deleting an application moves it to a
  trash kept for thirty days, and the toast that says so has *Undo*, which
  brings it back with its history and documents. Documents can now be
  renamed and deleted from the app: the *⋯* beside the title in the editor,
  or on a card on Documents. A renamed document takes its application, the
  base CV setting, its translations and the letters that name it along; a
  deleted one goes to a `.trash` folder in the workspace. The base CV, and a
  document other languages are translated from, cannot be deleted until
  that is changed.
- **Reminders come with the window closed.** With notifications on, closing
  the window leaves CV Studio in the tray (the menu bar on a Mac), where
  *Open CV Studio* and *Quit CV Studio* live, so a 9:00 follow-up still
  arrives. *Keep running when the window is closed* turns that off, and
  *Open at login* starts it in the tray when you log in. Both are in
  Settings › Notifications.
- **One CV Studio at a time.** Opening the app while it is already running
  brings the open window forward instead of starting a second copy on the
  same files.
- **Your settings survive a restart.** Theme, accent, language, time zone,
  notifications and the rest were kept in the window's own storage, which the
  desktop app lost at every launch (it serves the window from a new port each
  time, and that storage belongs to the port). They are now a file beside the
  app, handed to the window as it opens, so the theme is right before the
  first frame. Whatever this window had kept is moved into it on the first
  launch after the update. The record of reminders already sent moved with
  them, so a restart no longer sends one twice.
- **Your AI client can save the posting later.** `update_job_tracking` now
  takes the posting's link, text, location and where it was found, so "save
  the posting for Mistral AI" works after the application exists. A posting
  already saved is not replaced unless you asked for that.
- **Reminders, as system notifications (opt-in).** Settings › Notifications
  turns them on. Before an interview (10 minutes, 1 hour, both, or the day
  before and 1 hour before), with the time in yours and in theirs; and once a
  day, at the hour you pick, one notification for the follow-ups due that day
  and the ones already late. Each is sent once, and opening the app half an
  hour before an interview still gets you the reminder. *Send a test* shows
  where they appear. They come while the app is open, even in the background.
  This replaces the old once-a-day "applications need attention"
  notification, which was always on.
- **The posting, in one place.** On an application, the posting is no longer
  a tile among the documents pointing at the text beside it. It is one card:
  its header says how long it is and holds *Open on LinkedIn ↗* (or the
  site's name, for a referral or a recruiter's link) and *Edit*; the text is
  below. Not saved yet, the card is the paste box, with *Save the posting*
  and the sentence to ask your AI client instead. No link saved: *Add the
  link*. Documents are now only what you send, the CV and the letter.

## 0.21.0

- **Next up, on the home screen.** Above the applications list, a strip says
  what is coming: the next interview with a live countdown, your time and
  theirs, and Prepare and Add to calendar; the follow-ups that are late, with
  their logos and how late the oldest is (*Show them* filters the list to
  them); and this week in seven days, interviews as diamonds and follow-ups as
  rings, each day opening the calendar's week. When an interview is less than
  three hours away it takes the whole strip, with a checklist of what is ready.
  With only follow-ups due it is one slim line, and with nothing to act on it
  is not there at all. It shows on the full list, and steps aside while you
  filter, search or have an application open.
- **Search boxes and other placeholders are translated.** "Search
  applications", the posting box and the letter's fields now follow the app's
  language like the rest of the interface.

## 0.20.0

- **A little world on the time zone setting.** Settings › Language & region
  now draws the world in dots, shaded where it is night right now, with your
  zone's band and your city pinned beside its time. Cities where you have an
  interview coming up are marked and linked to yours. Hover to see the nearest
  city and its offset; click to switch to it.
- **Try it before you set it up.** The welcome screen has a second way in,
  under "Skip setup": *Try it with sample data* opens the app on the made-up
  workspace straight away, and your own folder is never touched. The welcome
  is a little tighter on laptop screens so it all fits without scrolling.
- **Sample companies with their logos.** Every company in the sample data now
  has its mark, drawn on a tile in its brand colour (from Simple Icons, which
  ships with the app, so nothing is fetched). The few that had no mark
  available were swapped for companies that do, among them Revolut, Figma,
  Adyen, Zalando, Klarna and Booking.com, with their own cities and zones.
- **A pass over every screen.**
  - The editor's top bar fits a smaller window: the language switch drops
    to flags, and *ATS check*, *Export PDF…* and *Render* no longer wrap or
    fall off the edge.
  - In the documents rail, the base CV leads its group with its translations
    tucked under it by language, instead of four rows all called "my-cv".
  - Time zones read as offsets everywhere you pick one: "São Paulo · UTC−3"
    rather than "São Paulo · America". Changing yours brings you back to the
    settings you were in.
  - The calendar's month puts *Coming up* under the grid on narrower windows,
    so events stay readable.
  - An application's document cards keep their buttons on one line and keep
    a sensible size on narrow windows. The interview row no longer stretches
    across the whole page.
  - Company logos on a dark tile get a faint ring in dark mode so they don't
    melt into the background.
  - French, Spanish and Portuguese say "1 envoyée" and "3 envoyées" instead
    of "envoyée(s)".
  - Smaller things: theme names are capitalised in Settings; a letter dated
    *Today* no longer shows an empty date field; an AI client that isn't set
    up no longer promises "two steps" above three; no stray space before
    "updated today" on the base CV card.

## 0.19.0

- **More light in the funnel.** The dots flowing to the stages still in play
  are a stream now: about one per application waiting there, spread across
  the band, each with its own size, glow and pace.
- **A Calendar tab.** Its overview opens on your next interview: who and
  which role, a live countdown to the second, two clocks (your time and
  theirs, with how far apart they are), what is ready for it (tailored CV,
  saved posting, notes), and buttons to prepare or add it to your calendar.
  Beside it, the month tinted by how busy each day was, with interview days
  marked. Below, **Journeys**: every application still in play as a lane
  across eight weeks, blue while you wait, ochre once interviewing, green at
  an offer, with a Today line; ahead of it, interviews glow with both times
  and follow-ups sit as rings, red and pulsing when overdue.
- **Month and Week views.** Month shows interviews, follow-ups, replies and
  offers on their days, with a quiet count of what was sent and closed, and
  Coming up for the next seven days, overdue first. Drag an interview or a
  follow-up to another day to move it. Week puts interviews at your hour,
  the other zone's time inside, and opens a card with both times and your
  notes.
- **Export .ics** puts interviews (at the right moment, whatever the zone)
  and follow-ups into any calendar app; "Add to my calendar" does one. The
  app itself still makes no network calls.
- **AI clients get `calendar`**: interviews and follow-ups ahead, each
  interview with its moment in UTC, and the .ics on request, so a client with
  a calendar connector can put them in your calendar.

- **Languages are opt-in.** Settings → Language & region → CVs in more than
  one language. Off, the app never mentions languages: no tabs, flags,
  filters or language questions when you tailor. In their place, one setting
  for the language your CVs print in (dates, month names, "present"). It is
  on by itself once a CV has a translation, and turning it off deletes
  nothing.
- **The base CV card in the sidebar** shows the page standing on a small
  stage, with its name, a flag for each language it comes in, how many CVs
  were tailored from it, and Open beside Design and Change.

## 0.18.0

- **The funnel chart follows the theme.** In light mode it sits on a white
  card like everything else, in the light palette; in dark mode it keeps the
  dark stage. Labels and the hover card adjust with it.
- **Sample data, to see the app in use.** Settings → Workspace → Open sample
  data switches to a separate folder, made fresh each time, with 64
  applications over five months in every status (follow-ups due, interviews
  coming up, offers to decide on), postings, notes, five tailored CVs, four
  cover letters, and the base CV in French, Spanish and Brazilian Portuguese.
  A pill in the top bar says you are looking at it and takes you back. Your
  own workspace is never written to, and a restart always opens it.
- **CV Studio in French, Spanish and Brazilian Portuguese.** The app speaks
  your computer's language, or the one you pick in Settings → Language &
  region. Screens, settings, the funnel's readings, messages and dialogs are
  translated, and dates and month names follow. Your CVs, letters, postings
  and notes are never touched: each document keeps its own language.
- **Interviews in their time zone and yours.** An application has an
  Interview field: the time as the invitation gave it, and the zone it is in,
  guessed from where the job is (London, São Paulo, New York…). Below it, the
  time for you: "Fri 25 Sep, 11:00 your time · 10:00 in London". Reminders
  use the real moment. AI clients can pass the zone with `interview_tz` when
  an invitation gives the employer's time. Settings → Language & region sets
  your own zone; it follows your computer by default.
- **Flags beside languages.** France, Spain, Brazil for Portuguese and the US
  for English, drawn rather than emoji so they look the same on Windows, on
  the base CV's language tabs, the Documents filter, the application's
  language and every language chip. The code stays beside the flag.

## 0.17.0

- **The funnel, rebuilt.** It opens on five numbers across the top, sent,
  heard back, interviewed, offers and accepted, counting up, with the rate
  between each pair and the step that loses the most marked. The chart sits
  on a dark stage in both themes, sweeps in column by column, and every stage
  has a label that never covers a number. Small lights travel along the paths
  to the stages still in play (awaiting a reply, still interviewing, deciding
  on an offer), so what can still change is what moves; an accepted offer
  glows. Hover a stage and its whole path lights up, with who is in it; click
  it and the list beside the chart shows them. Changing the range moves the
  chart from the old shape to the new one rather than redrawing it.
- **Beside and under the chart:** applications sent each week, with the weeks
  interviews happened; the applications still in play and what is next for
  each; which sources turn into interviews, by board; how many days answers
  take, each one a dot, with the ones that never came set apart; and up to
  three plain readings of all that, each shown only when the numbers support
  it. With reduced motion turned on, nothing moves.
- **Median reply time no longer counts being ghosted as a reply.** Marking an
  application ghosted is you giving up on an answer, and the day you did was
  being counted as the day they answered.
- **A third smaller.** The download is about 75 MB instead of 110 MB. The
  Chinese, Japanese and Korean fonts, two fifths of the fonts the app carried,
  are fetched the first time a CV needs one: when you add one of those
  languages, or open a CV written in one. Chinese is 22 MB, Japanese and
  Korean 11 and 12, once each, into CV Studio's folder in your app data, and
  checked against the file they replace before they are used. Without a
  connection the page still prints, in a font your computer has. An image
  library nothing used is gone too.

## 0.16.0

- **Cover letters are letters now.** They used to be CVs in disguise: the
  subject a section heading with a rule under it, the paragraphs entries, no
  date and no signature. A letter is now a Markdown file (a short header, and
  the letter below it as you would type it in an email) that CV Studio lays
  out itself: the letterhead of the CV it goes with, in that CV's font, colour
  and margins, then the place and date, a subject line, the letter, and your
  name. Change the CV's design and its letters follow. Letters you already
  had are converted the first time the app opens, and the old file is kept
  beside the new one as `.yaml.bak`.
- **Write on the letter itself.** The letter opens as its page, at its real
  size and in its real font, and you click and type. Select text for bold,
  italic, a link or a list, which is everything a letter prints. Beside it:
  the word count against about 350, whether it fits on one page, the CV it
  looks like, its language, where it is written from, the date, and an
  optional recipient. **PDF** shows the exact render; **Markdown** shows the
  file. **Export** gives the PDF, a Word file for recruiters who ask for one,
  or plain text for an application form's box.
- **Write one, from the application.** It makes the letter with everything
  but the words filled in: the subject, greeting and closing in the posting's
  language (« Madame, Monsieur, » in French), today's date, the look of the
  application's CV. It shows the sentence to ask your AI client if you want it
  to draft the paragraphs; AI clients get `create_letter` and `write_letter`.
- **An application reads as a page.** The company's logo, the role, where,
  and its status at the top; status, follow-up, fit, where you found it and
  its language in one row; the CV, the cover letter and the posting as cards
  with their pages; and the posting itself with its headings and lists, with
  the place, salary, travel and visa sponsorship pulled up as chips. A posting
  pasted as plain text gets its headings and lists found too.
- **Where you found it is chosen, not typed**: a menu of job boards with their
  logos, then the company's careers page, a referral, a recruiter, or
  anything else.
- **A CV in more than one language.** On Documents, **+ Add a language** on
  the base CV makes a copy in any of the 22 languages RenderCV prints, saved
  beside it (`my-cv.fr.yaml`) and linked to it. The copy already has its
  dates, month names and common section titles in the new language (a French
  one says "aujourd'hui" rather than "présent"), and your name, contact
  details, links, company names and design are left as they are. The text
  stays in the original language until you, or your AI client, translate it:
  the app shows the sentence to ask your client, ready to copy. Nothing in
  the app starts an AI client; you ask it, in Claude Desktop, ChatGPT,
  Hermes or Mistral Vibe.
- **Translations say what they are missing.** When the English CV changes,
  its French version shows what changed and not yet carried over, English
  then and now beside the French, in the editor and on its tab on Documents.
  **Mark as done** once it is up to date. Nothing is overwritten for you.
- **One design for every language.** A theme, margin or font change on the
  source reaches its translations, so they print alike. **Design** on a
  translation opens the source's.
- **Applications have a language**, read from the posting when it is added
  and changeable on the application. **Tailor a CV** copies the base CV in
  that language, and offers to add the language first when there is none.
- **Switch languages in the editor** from the bar at the top, and filter
  Documents by language once there is more than one.
- **A photo, if you want one.** Design has a **Photo** group: drop in a
  picture, crop it to a square, and it is saved small (600 × 600) in your CV
  Studio folder, with the original not kept. Each CV shows it or not, and CVs
  you tailor start the way their source is. A **Photo** chip in the editor
  turns it off for one application, and says so when the application is in
  the UK, the US or Ireland, where recruiters usually ask for CVs without
  one; the ATS check says the same. Its size and side of the page, which
  RenderCV keeps under Header, are in the Photo group now. Removing the photo
  takes it off every CV that showed it, so none of them stops rendering.
- Sheets opened from Design or Settings now open on top of them rather than
  behind.
- **A consistency pass.** Buttons in sheets are the same shape and height as
  the ones on the page, and every screen header's buttons are one height.
  A selected option is a white pill everywhere, so ochre only ever marks the
  one action on a screen; Settings → AI clients no longer shows four ochre
  buttons at once. Form labels read "Name" and "Headline" rather than the
  YAML keys. Applications list their CVs by name, without `.yaml`. The
  funnel's first stage says "All applications". A translated CV is listed by
  its name with its language, not as `my-cv.fr`, and only documents in
  another language than the base CV carry a language tag. The document
  count in the status bar keeps up with Documents.
- AI clients get `add_language`, `translation_status` and
  `mark_translation_current`, and `add_job` takes the posting's language.

## 0.15.0

- **Design is a screen, and it keeps the page in view.** It opens under the
  title bar with the groups RenderCV defines down the side (Theme, Page,
  Colors, Typography, Header, Section titles, Sections, Entries, Links,
  Templates), every setting of the chosen group in the middle, and your pages
  on the right as they re-render. A dot marks each setting your CV changes
  from the theme's default, with a Reset beside it. From the base CV card,
  **Design** opens the base CV's, which every tailored copy starts from.
- **The theme tiles are your CV.** Each one is your document rendered in that
  theme, with its page count, instead of a sketch of the theme.
- **Every design setting takes effect.** A setting in a group your file had
  never written, such as the header's alignment on a starter CV, used to be
  dropped without a word. Only what you change is written now, and template
  text keeps its line breaks.
- **A setup on first launch, over the whole window.** It opens on the mark
  and the name, animated, with what the app is and where your files live.
  Then four steps down a rail: the CV you already have, your name and contact
  details at the top of it, the theme and paper size it prints in, and an AI
  client to connect. Beside each is your own page, rendered as you type and as
  you switch themes, not a sample, and every theme tile is your CV in that
  theme. Every step can be skipped, and **Finish later** keeps what you
  entered. It comes back on the next launch if the base CV is still the
  placeholder, and **Settings → Workspace → Run setup again** brings it back
  any time. With reduced motion turned on, nothing moves.
- **Start from the CV you already have.** Setup imports a PDF of your CV,
  your LinkedIn profile saved as PDF, or LinkedIn's data archive (the .zip it
  emails you), and shows what it read (contact details, roles, education,
  skills, languages) before anything is saved, beside the result rendered.
  Anything it was unsure of is listed to check, such as a phone number with
  no country code. The file is read on your machine and nothing is uploaded;
  CV Studio never signs in to LinkedIn.
- **Documents shows your documents.** The base CV sits at the top as its
  whole first page, readable, beside how many CVs were tailored from it and
  how many went out with an application. Every other CV and letter is a card
  with its own rendered page, the application it was written for and its
  status. Pages missing or older than their file render one at a time while
  the screen is open.
- **Import on Documents** does the same for any CV later: it becomes a new
  document in your base CV's design, and the base is left alone.
- **The base CV card shows the base CV.** A snapshot of its first page, as
  actually rendered, sits in the card on Applications and on Documents, and
  clicking it opens the CV. It updates when you or a model change the file.
- **No CV says "Last updated in…" any more.** RenderCV prints it at the top
  of page one unless a file turns it off, and a design block rewritten by a
  model dropped the setting, so it crept back. Every render now turns it off,
  whatever the file says, and the switch is gone from Design. Your files are
  not changed.
- **The base CV says it is the base.** Open it and a **Base CV** chip sits
  where a tailored copy says what it came from, with how many CVs have been
  tailored from it; the document list tags it too.
- **ATS check.** Reads the CV's PDF the way an applicant tracking system
  does and shows you the text it gets, beside what went wrong: contact icons
  that extract as junk characters, a LinkedIn shown as a bare username,
  headings a parser will not recognise, entries missing or out of order in
  the text layer, roles without dates. The two commonest problems have a
  one-click fix. Against an application's saved posting, or one you paste,
  it lists the keywords the posting asks for and which ones the CV uses. From
  the editor's **ATS check** button, or from an application. Claude can run
  it too, with `ats_check`.
- **Applications Claude adds come with the company's logo.** Given the
  company's website, `add_job` fetches its icon from that site and shows it on
  the row; a second role at the same company reuses it. The request goes to
  the company's own site and nowhere else, and a logo that cannot be found
  never stops the application being added. `set_company_logo` takes a website
  as well as an image on disk.
- **Where each posting was found.** LinkedIn, Indeed, Glassdoor, Greenhouse,
  Welcome to the Jungle and the rest show their mark beside the role, worked
  out from the source or the link. Boards with no published mark get their
  initials.
- **What a tailored CV changed from the base, on the application.** Under the
  documents, every field that differs from the CV it was copied from, what it
  said before and what it says now, and whether the design changed.
- **Open the posting opens it.** The desktop app ignored links that open a new
  window, so the link to a posting did nothing. It now opens in your browser.
- **Two renders at once no longer break each other.** Rendering changed the
  working folder of the whole app, so a render that overlapped another could
  fail with an error about a file that was really there.

## 0.14.0

- **One workbench instead of two.** Only the title bar is dark now. The
  sidebars and the footer sit on the same paper as the work, so the window no
  longer reads as a dark frame bolted around a light page.
- **The title bar stays the same shape on every screen.** It carries the new
  mark, the three tabs and the AI clients, and nothing else. Search and New
  application live in the Applications header, the date range lives on the
  Funnel, and the editor keeps the tabs, with a crumb back to the list you
  came from.
- **The AI clients show their logos.** Connected ones carry a green dot on
  the corner; ones you have not set up are faded.
- **Ochre means one thing at a time.** It marks the primary button, the
  selected row and a follow-up that is due. An application with no CV says
  "Not tailored" quietly and offers **Tailor a CV** when you are on the row,
  rather than every row shouting it in orange.
- **An open application gets the room.** The table narrows to a list of
  companies and roles on the left, and the record takes the rest of the
  window, instead of the other way round.
- **The base CV is a card at the foot of the filters**, not a band across
  the top of the list.
- **The Funnel reads at a glance.** The rates are four tiles across the top,
  the bands are flat colour, and clicking a stage lists its applications
  beside the chart instead of underneath it.
- **Settings opens over the app** rather than replacing it.

## 0.13.0

- **Your documents have a screen.** Until now the only list of them lived
  inside the editor, so finding a CV meant already having one open — and a CV
  written for nothing, a master copy or an old version, was reachable from
  nowhere at all. **Documents** sits beside Applications and lists everything:
  the ones written for an application, each showing which one, and the ones
  written for nothing.
- **The base CV can be seen.** It was a thin band the colour of the table
  header, its name set smaller than the company names below it, with its
  buttons a screen-width away at the other edge. It is now its own surface,
  the name outranks the rows it is the parent of, and Open sits next to it.
- **Back knows where you came from.** Leaving a document returns you to the
  application it was written for, as before — or to Documents, if that is
  where you opened it and it belongs to no application. The button says which.
- **Jobs is called Applications**, in the tab, the search box, the footer and
  everywhere else the app had been saying both.

- **Hermes Agent is a fourth AI client.** One button in Settings → AI clients,
  the same as the others, and it covers Hermes Desktop, the TUI and the CLI at
  once, because they share one config. Run `/reload-mcp` and the tools are
  there without leaving the conversation you are in.
- That config is YAML you are likely to have hand-written, so it is **edited
  rather than rewritten**: your comments, your ordering, your other servers and
  whatever you set on this one — a timeout, an environment variable, a tool
  filter — all stay exactly as they were. Only the command and the workspace
  are ours to write.
- Edits that arrive through Hermes are **marked as Hermes'**, beside the field,
  in the outline and in the page margin, like every other client's.

## 0.12.3

- **Release notes say what changed.** Every release used to carry the same
  paragraph about Apple quarantine and SmartScreen and nothing about the
  version you were installing. The notes now come from this file; the install
  note is still there, folded away at the bottom where it belongs.
- **An update comes to you.** When a new version is waiting the app shows it,
  with what changed in it, and installs and restarts in one step. It used to be
  a toast telling you to go and look in Settings, which is a notification about
  a notification. Saying **Later** means later — it will not ask again for that
  version, and Settings still has it whenever you want it.

## 0.12.2

- Claude can now record **which CV was sent for which application**, not only
  read it. Tailoring end to end — copy your base CV, edit it, attach it to the
  job — is one conversation instead of a conversation and then a click.
- A wrong path is refused rather than written: it has to be inside the
  workspace, exist, and be the right kind of document.
- `MCP.md` gained a **What it cannot do** section — a straight map of what an
  AI client can and cannot reach in your workspace, checked against the tools
  rather than remembered.

## 0.12.1

- The editor is **no longer a third tab**. You reach a document by opening it
  from an application or from your base CV, and **← Applications** — or `Esc` —
  takes you back to the application it was written for, with its row selected.
  If a filter was hiding that row, going back widens the filter to find it.
- The top bar **stops rearranging itself** when you switch screens.

## 0.12.0

- **The app opens on your applications.** The work is applying for jobs; a CV
  is something an application either has or has not got yet.
- **A base CV.** One document every tailored copy starts from, pinned above the
  list. It lives in the workspace rather than in the browser, so the AI clients
  you have connected can see it too.
- **Tailor in one click.** An application with no CV offers to make one: it
  copies the base, names it after the company and role, attaches it and opens
  it. What it was copied from is recorded, so every field you then change is
  marked as differing from the base.
- A row with a cover letter and no CV used to hide the letter. It doesn't now.

## 0.11.0

- **Add and remove sections and entries from the Form tab.** Every section has
  an Add under it, every entry a ×, and there is an Add a section at the end. A
  new entry copies the shape of its neighbours; a new section asks which kind
  once.
- Clearing a date no longer breaks the render. An empty date has to be absent,
  not empty, and it was being written as empty.

## 0.11.1

- **Clicking a block on the rendered page works again.** It had been silently
  broken on seven of the nine themes RenderCV ships: the page was a picture and
  nothing said why. Entries with no dates were the trigger.
- The page's click targets now hug the text column exactly, measured from the
  document rather than assumed from the image.

## 0.10.0

- **Form and YAML sit beside the page** instead of replacing it, so the render
  is on screen while you type rather than a tab away. Drag the divider to
  change the share; it stays where you put it.
- Put the caret in a field, or on a line of YAML, and the page highlights that
  entry and scrolls to it. Click a block on the page and the left pane goes to
  it.

## 0.9.0

- **Edit the CV on the page itself.** Click any block and a card opens beside
  it with that entry's fields; the page steps aside to make room. Arrow keys
  walk it from block to block. The form column that used to stand there
  permanently is gone.
- When the page cannot be made clickable, it now says so and why, instead of
  looking broken.

## 0.8.1

- The release build refuses to run when the tag and the app version disagree.
  v0.8.0 shipped binaries that called themselves 0.7.0, so the updater offered
  0.7.0 to machines already running it and nothing ever arrived.
