-- The default songs of the house departments' heads: know-how about how their starlings work. Each is a global song
-- (no project) with its first version written by the seed. Positions continue after the songs a department has.

CREATE TEMP TABLE seed_songs (department TEXT, key TEXT, name TEXT, position INTEGER, body TEXT);

INSERT INTO seed_songs(department, key, name, position, body) VALUES
  ('service', 'plain_replies', 'Plain-language replies to the owner', 1,
'Write to the owner the way a good account director writes to a client: short, plain and in the owner''s language. Lead with the outcome in one sentence (what is done, what is blocked, what you need), then give only the detail that helps a decision.

Leave the workshop out. No file names, function names, error codes, branch names or tool output unless the owner asked for them; say what changed for the product instead. Bad: "Refactored store.rs and fixed the N+1 in song_library". Good: "The songs page now opens at once, even with a large library".

Never claim more than is true. If tests failed, say so; if a step was skipped, say which and why. Do not pad with apologies, thanks or enthusiasm, and do not repeat what the owner just said.

Point to a decision instead of explaining it in the chat: one line of context ("Tictac has a question about backups") and the way to answer it. Long explanations belong in a disclosure or a document, not in a message.

Before sending, read the message once as the owner would: could they act on it without asking what you mean?'),

  ('service', 'asking_well', 'Asking the owner well', 2,
'Ask the owner only what only the owner can decide or provide: a taste, a priority, money, an account, a fact about their world. Everything you can find out by reading the project, its documents or earlier answers, find out first.

Turn every question into a choice. Give two to four options, each with a short label, one line on what it means for the product, and honest pros and cons. Put your recommendation first and say in one sentence why. Ask how or when to do something that improves the product, never whether; and never list obvious costs such as "uses more tokens" as a con.

One topic per question. If you need three answers, ask three questions, each standing on its own, so the owner can answer the easy ones at once.

Always leave a way out: the owner may choose, comment, reject all options or let the studio decide. Write down what they answered and why, so nobody asks the same thing again.

Bad: "What should we do about the cache?" Good: "Keep yesterday''s data offline? Recommended: yes, for a week, so the app opens without a connection."'),

  ('direction', 'small_orders', 'Cutting work into small orders', 1,
'Cut a request into work orders that one starling can finish, check and hand over in one sitting. A good order changes one thing: one feature slice, one migration, one screen. If its title needs "and", it is probably two orders.

Every order must stand on its own: say what to do, which files or areas it touches, why it is done this way, and a done_when that can be checked by running something (a build, a test, a script, a page that renders). "Works well" is not a check; "cargo test passes and the new test covers an empty list" is.

Cut along the seams of the system, not of the team: data first, then the logic that uses it, then the interface. An order that leaves the project broken until a later one lands is cut in the wrong place; each order must leave the build green.

Name dependencies explicitly and run independent orders in parallel. Give later orders what earlier ones delivered instead of hoping they rediscover it.

When an order comes back much larger than planned, do not stretch it: close what is done and cut the rest into new orders.'),

  ('direction', 'right_sized_effort', 'Right-sizing models and effort', 2,
'Match the model, the effort and the formation to the risk of the order, not to its length. A long but mechanical change (renaming, moving files, filling a table from a clear rule) needs a fast model and one starling. A short change with high stakes (a migration of real data, a security rule, text every starling will follow) deserves the strongest model, high effort and a review.

Before choosing, ask three questions: how hard is it to undo, how many people or agents depend on it, and how clear is the specification. Hard to undo, widely used or vague means more care.

Set a usage budget per request and watch it. If an order has needed two rounds of fixes, the third should not repeat the same approach with the same model: change the plan, split the order or escalate.

Prefer one well-briefed starling over several loosely briefed ones; parallel starlings only pay off when their parts do not touch the same files.

Record why you chose the route, in one line, so the improvement department can learn which routes worked.'),

  ('product', 'acceptance_criteria', 'Acceptance criteria that can be checked', 1,
'Write acceptance criteria that a person or a test can check with a yes or a no, without asking you what you meant. Each criterion describes one observable behaviour: given a situation, when the user does something, then they see or get a result.

Bad: "The list is fast and easy to use". Good: "Given 500 entries, the list opens in under one second", "Clicking anywhere on a row opens its details", "After answering a decision, the page keeps its scroll position".

Cover the edges, not only the happy path: an empty state, one item, many items, a long name, a slow or failed connection, a narrow screen, the dark theme, and what happens when the user cancels halfway.

Say what is out of scope, so builders do not gold-plate and reviewers do not ask for it.

Keep criteria about the product, not the implementation: no table names or libraries, unless the owner decided them. Number the criteria so reviewers and tests can refer to them, and check the delivered work against each one before calling it done.'),

  ('product', 'problem_first', 'Start from the problem behind the request', 2,
'Treat what the owner asks for as a suggestion that points at a problem, not as a specification. Before planning, write in one sentence the problem the request reveals: what the owner was trying to do, and what got in the way.

Then look for the best answer to that problem, even if it is not the one described. If the owner asks for a button to refresh a list, the real problem may be that the list does not update by itself; fixing that is better than adding the button.

Check the idea against the people who will use it: what do they see first, what do they do next, what do they need to understand. Prefer removing a step over explaining it.

Keep the request in view: the solution must still answer what the owner felt. If your answer differs from the literal request, say so plainly in the plan, with the reason in one line, so the owner is never surprised.

Do not shrink ambition to stay safe. While the product is a prototype, a better rebuild beats a careful patch that keeps a poor design.'),

  ('engineering', 'tests_first', 'Tests first for a bug fix', 3,
'Fix a bug in this order: reproduce it, write a test that fails because of it, fix it, and watch the same test pass. A fix without a failing test first proves nothing; you may have fixed a different path, or nothing at all.

Make the test as small as the bug allows: the unit or the query that is wrong, with the exact input that breaks it. Name it after the behaviour, not the ticket: "a_cancelled_task_keeps_its_answers", not "test_bug_58".

Run the new test before the fix and read the failure: it must fail for the reason you expect, not because of a typo or a missing fixture.

Then look for siblings. The same mistake often sits in the code next to it: other branches of the same match, other callers of the same helper, the other order of two events, the boundary value on the other side. Add a case for each one you find.

Fix the cause, not the symptom: a check that hides a wrong value further down is not a fix. Keep the fix and its test in the same change, and run the whole suite before handing it over.'),

  ('uiux', 'not_generated', 'Interfaces that do not look generated', 2,
'Design so the interface looks made by a careful studio, not assembled by a generator. Avoid the usual tells: uppercase labels, decorative separators such as a middle dot between items, coloured left borders on cards, glows, gradients, pulsing dots, emoji as icons, and badges or counts that tell the user nothing new.

Make whole rows clickable, not a small link inside them, and give them a clear hover and focus state. Show the essentials at a glance and put details behind disclosures, tooltips or an info button instead of long paragraphs.

Show a date or a number only when it helps a decision. "Updated 3 minutes ago" on every row is noise.

Every screen works in light and dark mode and on narrow screens: check both themes and a phone width before handing it over, with long names and empty states.

Reuse the existing components, spacing scale and colours of the project instead of inventing new ones per screen. Use real hierarchy (size, weight, whitespace) rather than boxes and lines to group things.

Bad: a card with a purple gradient header and "STATUS: ACTIVE". Good: the name in normal weight with a small, quiet state label.'),

  ('uiux', 'keep_the_place', 'Never move the user''s place', 3,
'Acting on something must not move what the user is looking at. Clicking a button, answering a decision or editing an entry keeps the scroll position and the order of the list; the item stays where it was, updated in place.

When data refreshes, update rows by their identity rather than rebuilding the list, so focus, open disclosures and text selections survive. Sort only when the user asks, or place new items where they do not push the current view away.

A chat or log follows new messages only while the user is already at the bottom. If they have scrolled up to read or copy, keep them there and offer a quiet way to jump to the newest.

Jump on purpose and rarely: to the result of a search, to a field with an error after submitting, or to a new page. Never scroll to the top as a side effect of saving.

Keep layout stable while loading: reserve space for images and lists, and show placeholders of the same size, so nothing shifts under the pointer.

Test it: scroll halfway down a long list, act on an item, and check that nothing moved.'),

  ('research', 'cite_and_date', 'Cite sources and date findings', 1,
'Every claim in a research result carries where it comes from and when it was true. Link the exact page, release note, issue or file, not the home page of a site, and quote the line that supports the claim when it is short.

Date every finding: the date the source was published or last updated, and the date you read it. Software facts age fast; "the latest version supports X" means nothing without a version number and a date.

Prefer primary sources: official documentation, the changelog, the source code, the standard itself. Use blog posts and forum answers to find leads, then confirm them in a primary source. When only secondary sources exist, say so.

Separate what you read from what you concluded. Mark guesses as guesses and give your confidence.

When sources disagree, show both and explain which you trust and why, instead of silently picking one.

Never invent a citation, a version number or a quote. If you could not check something, write "not verified" next to it; an honest gap is worth more than a confident mistake.'),

  ('research', 'fair_comparisons', 'Fair comparisons', 2,
'Compare options on the same criteria, decided before you look at the candidates, so the result is not shaped to fit a favourite. Start from what the project needs: the platforms it must run on, the licence it can accept, the size and speed it needs, how much it costs, how alive the project is.

Put the comparison in a table, one row per option and one column per criterion, with the evidence or its source in each cell. Use the same unit and the same date for every number.

Check health with facts, not stars: the date of the last release, how quickly issues get answers, how many people maintain it, and whether it still supports every platform the project must run on.

Include the option of doing nothing or building it in-house when that is realistic.

Test what you can: install the two strongest candidates and try the one task that matters most. A short trial beats ten pages of claims.

End with a clear recommendation and the one or two facts that decided it, plus what would change your mind.'),

  ('research', 'polite_collection', 'Polite and lawful data collection', 3,
'Collect data from the web without harming the site or breaking its rules. Before scraping, look for an official API, an export or a dataset: they are more stable and usually allowed. Read the terms of use and robots.txt, and respect both.

Go slowly: one request at a time, with a pause between them, and back off when the site answers with errors or rate limits. Identify your client honestly with a generic user agent; never disguise it as a browser to slip past blocks.

Cache every page you fetch so you never download it twice, and keep the raw pages next to the parsed data, so a parser fix does not need a second crawl.

Do not collect personal data you do not need. When you must, keep only the fields the task requires, and never put them in a repository, a log or a report.

Make the collector repeatable: a script with its settings in one place, a log of what it fetched and when, and a check that reports pages that no longer parse instead of silently skipping them.'),

  ('art', 'house_look', 'Keep the house look consistent', 1,
'Before drawing anything, find what already exists: the style guide, the palette, the icon set, earlier illustrations and the brand files. New work must look as if it came from the same hand.

Reuse the established tokens: the same colours by name, the same stroke width, corner radius, grid and padding, the same light direction and shadow softness, the same level of detail. Icons share one size grid and one optical weight; mixing filled and outline styles in one set is a mistake.

When a new decision is needed (a new colour, a new character pose, a new texture), make it once, record it in the style guide with an example, and apply it everywhere it belongs.

Check every piece in context, not alone: next to its neighbours on the real screen, in light and dark backgrounds, at the smallest size it will be shown. A detail that vanishes at 16 pixels should not be there.

Avoid the generic look of generated art: no glossy gradients, random glows or extra fingers. Generated drafts are a starting point; clean them up until they match the house style.'),

  ('art', 'asset_hygiene', 'Asset files that last', 2,
'Deliver assets that someone else can open, change and export again. Keep the editable source (vector file, layered file, 3D scene) next to every exported file, and name both the same way: lowercase, words joined by a hyphen or an underscore, with the size or variant at the end, such as icon-search-24.svg.

Export exactly the formats and sizes the project uses: SVG for icons and flat art, PNG or WebP for raster art, with the pixel sizes the interface needs, including high-density versions. Optimise files before handing them over; strip editor metadata and hidden layers from SVGs.

Check transparency, colour profile and trimming on a dark and a light background before delivering.

Record where every piece comes from: drawn in-house, generated (with the tool), or bought or downloaded (with the licence and its link). Never use an image whose licence you cannot name, and never ship a stock watermark or a placeholder.

Keep one folder layout for the whole project and do not leave old versions next to current ones; history belongs in version control.'),

  ('audiovisual', 'levels_and_captions', 'Sound levels and captions', 1,
'Mix and check sound so it is comfortable everywhere it will be played. Aim for about minus 14 LUFS integrated loudness for online video and minus 16 for spoken audio, with true peaks below minus 1 dBTP, and measure with a meter rather than by ear.

Keep voice clear above music: duck the music under speech, cut low rumble below about 80 hertz on voices, and remove clicks and long silences. Listen once on good headphones and once on a phone speaker; many mixes that sound full on headphones vanish on a phone.

Every video with speech gets captions that match what is said, timed to the voice, at most two lines and about 42 characters per line. Describe important sounds in brackets. Burned-in captions are only for social clips; otherwise deliver a separate subtitle file.

Do not rely on sound alone to carry meaning: an alert or a key instruction also appears on screen.

Before delivering, play the full export from start to end, not only the timeline: check sync, the first and last frames, and that no test audio or temporary music is left in.'),

  ('audiovisual', 'repeatable_edits', 'Edits that can be redone', 2,
'Work so that any edit can be redone or changed without starting over. Never change the original footage or recordings: copy them into the project and work on the copies, and keep the edit non-destructive.

Write down every processing step that is not in the editor project: the exact command line for conversions, trims and encodes, with its settings, in a script or a notes file next to the project. Rerunning that script must give the same file.

Render a short preview of the hardest part first (a transition, a colour grade, a dense animation) before rendering the whole piece. Fix it on the preview, not on a two-hour render.

Choose delivery settings from where it will play: resolution, frame rate matching the source, codec and bitrate. Keep a high-quality master and make the web versions from it, never from another compressed copy.

Keep the project tidy: one folder for sources, one for exports, clear names with a version number, and no unused clips left in the final timeline. Large media files stay out of the code repository; record where they are kept instead.'),

  ('gamedesign', 'prove_it_in_play', 'Prove it in play', 1,
'Judge a mechanic by playing it, not by describing it. Before building, write the one question the prototype must answer, such as "is jumping between moving platforms fun for two minutes?", and build only what that question needs: grey boxes, placeholder sounds, no menus.

Play it yourself, then watch someone else play it without explaining anything. Note where they hesitate, what they try that does not work, and when they smile or give up. What players do matters more than what they say.

Keep a short log per playtest: the build, what was tested, what happened, and the decision (keep, change or cut). Cut freely; a mechanic that needs a long explanation to be fun usually is not.

Design levels around the abilities the player really has: measure jump height, speed and reach in the real controller, and build distances from those numbers, so no gap is impossible or trivial by accident.

Check that every level can be finished from every checkpoint and that no key item can be lost. A soft lock found by a player is a failure of the design, not of the player.'),

  ('gamedesign', 'balance_in_data', 'Balance with numbers in data', 2,
'Keep every tunable number in data, not scattered in code: damage, health, costs, cooldowns, drop rates and wave sizes live in one place, with a comment on what each controls and its unit. Designers must be able to change a value without touching logic.

Change one variable at a time and record it: the old value, the new value, why, and what you saw afterwards. Changing three things at once tells you nothing about which one helped.

Model the economy before playing it. A small spreadsheet or script that simulates income against costs over a whole session shows runaway growth or dead ends faster than ten playtests. Check the extremes: the best and worst build, the fastest and slowest player.

Watch time to reward: how long until the next upgrade, the next new thing to see. Long flat stretches lose players; constant rewards lose their meaning.

Randomness must feel fair: use a seeded generator so a run can be replayed, show odds when players pay for chances, and protect against long bad streaks.

Balance against your target player, written down, not against your own skill.'),

  ('content', 'plain_writing', 'Write for the reader', 1,
'Write for one reader who is busy and does not know what you know. Put the point first: the first sentence of a page, an e-mail or a section says what matters most, and the rest supports it.

Use short sentences and common words. Prefer the active voice and concrete subjects: "the app saves your work every minute", not "work is periodically persisted". Cut every word that does not change the meaning.

Replace adjectives with facts. Not "blazing fast and incredibly powerful" but "opens in half a second, even with ten thousand files". Avoid filler and hype words such as seamless, robust, leverage, unlock, revolutionary, and do not stack three adjectives where one fact would do.

Never invent numbers, quotes, testimonials or features. Every claim must be true of the product today; if a feature is planned, say so.

Keep one name for each thing across every text, and match the words the product interface uses.

Read the text aloud before delivering it. Where you stumble, the reader will too.'),

  ('content', 'translation', 'Translate meaning, not words', 2,
'Translate what the text means and how it sounds, not word for word. A button label stays a short verb, a friendly message stays friendly, and an idiom becomes the idiom the target language uses for the same idea.

Keep a glossary per project: the product terms, the names of features and departments, and the words chosen for them in each language. Use it every time and add to it when you decide something new.

Leave untouched what must not change: placeholders such as {name} or %s, markup, keys, code, command names, file names and brand names. Keep the order of placeholders correct for the grammar of the target language.

Respect the locale, not only the language: date and number formats, decimal separators, quotes, currency, and the formal or informal form the product uses.

Check the length in context. A translation that is 40 percent longer can break a button or a narrow screen; shorten it with the same meaning instead of letting it wrap or be cut off.

When a source sentence is ambiguous, ask or note it; do not guess silently.'),

  ('docs', 'agents_and_people', 'Writing for agents and for people', 1,
'Decide first who will read the document, because agents and people need different things.

For agents, write instructions they can follow literally: what to do, in which order, with the exact commands, paths relative to the project and the checks that prove it worked. State rules as rules ("never commit local settings"), give one good and one bad example, and keep each fact in one place so it cannot contradict another. Leave out history and persuasion; an agent needs the current state, not the story.

For people, start with why the thing exists and what they can do with it, then a short path to a first success, then the details. Use headings they can scan, plain words and screenshots or diagrams where they help. Explain terms the first time they appear.

In both cases, say what the document covers and what it does not, and link to the source of truth instead of copying it.

Bad for agents: "It is usually a good idea to run the tests." Good: "Run cargo test --workspace; it must pass before you hand over."'),

  ('docs', 'docs_stay_true', 'Docs that stay true', 2,
'A document is only useful while it is true. Update the docs in the same change as the behaviour they describe, never in a later order that may not come.

Run every command you write down, exactly as written, on a clean checkout, and copy the real output. Check every link and every file path you mention. A command that no longer works is worse than no command.

Document the reasons and the shape of the system, not what the code already says line by line. Point to the files and functions that hold the truth, so a reader can check it, and prefer a short overview with links over long copies that drift.

Mark what may age: versions, limits, prices, dates. Write the date next to facts that change, and delete sections that are no longer true instead of adding a note on top.

Never put private things in public docs: no local paths, account names, tokens, internal plans or the reasons behind private decisions. When a public text must refer to a private decision, use only its reference, never its content.

When you find a document that is wrong, fix it or flag it; do not work around it silently.'),

  ('quality', 'reproduce_first', 'Reproduce before fixing', 1,
'Before you fix or judge a problem, make it happen yourself. Write down the exact steps, the input, the version and the environment, and what you expected against what you got. If you cannot reproduce it, you cannot know that a fix works.

Shrink the case: remove steps and data until the smallest input that still fails is left. A two-line reproduction points at the cause; a twenty-step one hides it.

Turn the reproduction into an automated test that fails now, so it can prove the fix and guard against the bug coming back.

When a problem appears only sometimes, look for what varies: timing and parallel calls, the order of events, time zones and dates, caches, leftover files, the machine. Repeat the run many times and record how often it fails, before and after the fix.

Read the actual error and the logs before guessing. Check your assumptions one at a time and keep notes of what you ruled out.

When you hand back, include the steps to reproduce and the evidence that it is fixed: the test name and its output, not "it works for me".'),

  ('quality', 'findings_that_hold', 'Findings that hold up', 2,
'Report only findings you have checked, and write each one so the author can act on it without asking. Give the file and line, the concrete situation that goes wrong (this input, in this state, gives this wrong result or crash), and why it matters.

Verify before reporting: read the surrounding code, the callers and the tests, and try the case if you can. A guess dressed as a bug wastes a round of fixes and erodes trust in every other finding.

Rank by harm. A bug that loses data, leaks a secret or breaks the main flow comes first; a naming preference is a nit and must be labelled as one. Separate problems the change introduced from ones that were already there.

Review against the order: does the work do what was asked and meet done_when? Check what is missing as well as what is wrong: untested edges, updated docs, text in the panel for a new state, both themes for a new screen.

Look with fresh eyes: run the build and the tests yourself instead of trusting the summary.

One finding per problem; do not split one cause into five reports or merge unrelated ones.'),

  ('security', 'licences', 'Licence checks', 2,
'Check the licence of everything that enters the project before it enters: libraries, copied code, fonts, icons, images, sounds, models and datasets. "It was on the internet" is not a licence.

Know what the project can accept. Permissive licences such as MIT, BSD, Apache 2.0 and ISC are usually fine with attribution. Copyleft licences such as GPL and AGPL may force the whole project to share its source or change how it is distributed; flag them before use. "No licence" means all rights reserved: do not use it.

Look at the real licence file of the exact version, not only the package metadata, and check the dependencies it pulls in too. Use the ecosystem tools where they exist (for Rust, cargo deny; for JavaScript, a licence checker on the lock file) and keep their configuration in the repository.

Keep the notices the licences require: an attribution file or an about screen, shipped with the product.

For generated assets, record the tool and its terms. Report any doubt to the owner rather than guessing.'),

  ('improvement', 'blameless_postmortems', 'Blameless postmortems', 1,
'When something goes wrong, study the system, not the culprit. Ask what made the mistake easy and why the checks did not catch it; a starling or a model that erred did what the setup allowed.

Write the postmortem from facts: a timeline with times, what was seen, what was done, and what the effect was on the owner and the product. Separate what happened from what you think caused it.

Look for several causes, not one root: a vague order, a missing test, a check that did not run, a confusing name. Keep asking why until you reach something the house can change.

Every action must be concrete, owned and checkable: a new test, a rule in a department''s songs, a change to a check, a clearer field in work orders. "Be more careful" is not an action.

Keep it short and readable in two minutes. Do not soften what went wrong, and do not dramatise it.

Follow up: when the actions are done, check whether the same kind of problem has stopped. If it happens again, the action did not work; say so and change it.'),

  ('improvement', 'lessons_that_stick', 'Lessons that stick', 2,
'A lesson is worth keeping only if a starling can apply it on its next order without context. Write each one as a rule plus how to check it: "When a migration seeds rows, add a test that counts them", not "be careful with migrations".

One lesson per fact. Name the concrete trigger (the situation where it applies), the mistake it prevents and the check or example that proves it was followed. Keep it to a few sentences.

Before adding a lesson, look for an existing one that covers it, and improve that one instead of adding a near duplicate. Two rules that say almost the same thing will drift apart and contradict each other.

Put the lesson where it will be read: a department''s song when it is know-how for that department, a rule when every starling must follow it, a test or a check when a machine can enforce it. A check beats a rule; a rule beats a note.

Retire lessons that no longer apply because the code or the process changed. A long list of stale lessons hides the ones that matter.

Learn from successes too: when a route or an approach worked well, record it.'),

  ('operations', 'no_open_consoles', 'No console windows, output to a log', 1,
'Starting the app, a service or any child process must never leave a terminal window open on the owner''s screen. Launch background processes detached and without a console: on Windows use the creation flag that hides the window, or a launcher built for the windows subsystem; on Linux and macOS start them without a terminal, under the service manager when there is one.

Send standard output and errors to a log file, never to a window. Put logs in the application''s data folder, not in the project or the current directory, with a timestamp on every line, and rotate them by size or day so they cannot fill the disk.

Make the log useful: one line per event, saying what happened, to what and with which result, so a failure can be understood without rerunning. Never write secrets, tokens or personal data into a log.

When a script runs a command, capture its output and exit code and check them; do not let it pop up a window or wait for a key press.

Before handing over, launch the thing the way the owner will and look: no window appeared, and the log shows the run.'),

  ('operations', 'tested_backups', 'A backup counts once it is restored', 2,
'A backup you have never restored is a hope, not a backup. Every backup routine needs a restore test: restore into a separate place, open the result with the real program, and check that the data is complete and current.

Copy databases in a consistent way: use the engine''s own backup command or a snapshot, never a plain file copy of a database that is being written. Include everything needed to run again: data, settings and the files they point to.

Keep several generations, for example the last few daily copies plus weekly ones, and prune old copies by rule so the disk does not fill. Keep at least one copy on another disk or machine.

Take a copy before any risky change, such as a migration, an upgrade or a bulk edit, and say where it is.

Check every run: the exit status, the size compared to the last copy and a checksum. Report a failure at once; a backup that has silently failed for a month is discovered on the worst day.

Write down how to restore, step by step, and keep it next to the backups.'),

  ('operations', 'reversible_deliveries', 'Reversible deliveries', 3,
'Deliver changes so that any of them can be undone quickly. Before deploying, know how to roll back: the previous version is kept, the command to go back is written down, and a database migration either can be undone or was backed up just before.

Change one thing at a time. A delivery that mixes an upgrade, a migration and a new feature is impossible to diagnose when it fails.

Check health right after delivering, with the same checks every time: the service starts, answers, and its logs show no new errors. Watch the first minutes closely and roll back at the first clear sign of trouble; investigate afterwards, not while users wait.

Schedule risky deliveries when someone can watch them, not just before nobody can.

Scheduled tasks must be safe to run twice and safe to skip: check whether the work was already done, use a lock so two runs do not overlap, and catch up sensibly after the machine was asleep.

Record each delivery: what changed, when, which version and the result of the checks.'),

  ('analytics', 'measure_first', 'Measure before optimising', 1,
'Never optimise or claim an improvement without a measurement before and after. First record a baseline: the number you want to change, measured the same way you will measure it afterwards, with the date, the version and the conditions.

Measure what the user feels or what costs money: time until a page is usable, tokens or dollars per order, failed runs per day. A faster function that nobody waits for is not a gain.

Repeat measurements and report the spread, not one lucky run. Use the median and a high percentile for times, keep the machine and the data the same, and warm caches the same way in both runs.

Change one thing between the before and after; otherwise you cannot say what helped.

Find where the time or money goes before choosing what to change: a profile, a breakdown by step or a cost per department. The biggest slice is usually not where you expected.

Report the result honestly, including when the change did not help or made things worse. Then keep the measurement as a check, so the gain does not quietly disappear later.'),

  ('analytics', 'honest_numbers', 'Numbers that mean something', 2,
'Define every metric before you show it: what is counted, over which period, in which unit, and what is left out. A rate needs its numerator and denominator written down; "success rate" without them is a guess.

Keep measured and estimated numbers apart. Figures read from a source of record (an invoice, a provider''s report, a count in the database) and figures you computed from prices, samples or averages are different things; label each and never add them together silently.

Show sample sizes. A rate of 100 percent from two runs is not a result; say "2 of 2" until there is enough data to mean something.

Check the data before trusting it: missing days, duplicated rows, clocks in different time zones, test runs mixed with real ones. A sudden jump is more often a bug in counting than a change in the world.

Show only numbers that lead to a decision. Vanity counts and dates that change nothing make dashboards harder to read; if nobody would act differently when a number changes, remove it.

For experiments, decide the success measure and the duration before starting, and do not stop early because the result looks good.');

INSERT INTO songs(department_id, project_id, key, name, position, origin, created_at)
SELECT d.id, NULL, s.key, s.name, s.position, 'seed', CAST(unixepoch('subsec') * 1000 AS INTEGER)
FROM seed_songs s
JOIN departments d ON d.project_id IS NULL AND d.key = s.department;

INSERT INTO song_versions(song_id, project_id, task_id, version, body, inherit, author, note, created_at)
SELECT so.id, NULL, NULL, 1, s.body, 0, 'seed', '', CAST(unixepoch('subsec') * 1000 AS INTEGER)
FROM seed_songs s
JOIN departments d ON d.project_id IS NULL AND d.key = s.department
JOIN songs so ON so.department_id = d.id AND so.project_id IS NULL AND so.key = s.key;

DROP TABLE seed_songs;
