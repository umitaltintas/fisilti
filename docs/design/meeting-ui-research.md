# Meeting screens: design research

Research behind the November 2026 pass over the meeting screens
(`src/components/settings/meeting/`). Each section ends with what it means for
Fısıltı. Claims taken from a vendor's own documentation or a standard are
marked **primary**; claims from reviews, teardowns and digests are marked
**secondary** and were treated as weaker evidence.

## 1. Apple Human Interface Guidelines (macOS)

| Finding                                                                                                                                                                                                 | Source                                                                                                                                                                             |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Put the most important items near the top and leading side; people read top to bottom, leading to trailing.                                                                                             | [HIG Layout](https://developer.apple.com/design/human-interface-guidelines/layout) (primary)                                                                                       |
| "Avoid placing controls or critical information at the bottom of a window. People often move windows so that the bottom edge is below the bottom of the screen."                                        | [HIG Layout → macOS](https://developer.apple.com/design/human-interface-guidelines/layout) (primary)                                                                               |
| Use progressive disclosure (disclosure triangles, menus) to reduce how much is shown at first.                                                                                                          | [HIG Layout](https://developer.apple.com/design/human-interface-guidelines/layout) (primary)                                                                                       |
| Group related items with negative space, container shapes or separators; aligned items read as related.                                                                                                 | [HIG Layout](https://developer.apple.com/design/human-interface-guidelines/layout) (primary)                                                                                       |
| Keep functionality the same as the available space changes; change how much is visible, not what exists. Horizontally adjacent views may need to stack when space is short.                             | [HIG Layout → Adaptability](https://developer.apple.com/design/human-interface-guidelines/layout) (primary)                                                                        |
| A sidebar needs a lot of horizontal space; on macOS "consider automatically hiding and revealing a sidebar when its container window resizes".                                                          | [HIG Sidebars](https://developer.apple.com/design/human-interface-guidelines/sidebars) (primary)                                                                                   |
| macOS default text size is 13 pt, minimum 10 pt. Built-in styles: Large Title 26, Title 1 22, Title 2 17, Title 3 15, Headline 13 bold, Body 13, Callout 12, Subheadline 11, Footnote/Caption 10.       | [HIG Typography](https://developer.apple.com/design/human-interface-guidelines/typography) (primary)                                                                               |
| Use weight, size and colour for hierarchy; minimise the number of typefaces; avoid light weights.                                                                                                       | [HIG Typography](https://developer.apple.com/design/human-interface-guidelines/typography) (primary)                                                                               |
| Apple publishes no numeric minimum window width; third-party digests suggest designing the minimum around usability at the smallest size (examples: 600×400 for a main window, ~460×300 for a utility). | [platform-design-skills](https://github.com/ehmo/platform-design-skills/blob/main/skills/macos/SKILL.md), [SaglitzDesign](https://saglitz.com/design/macos-app-design) (secondary) |

**For Fısıltı**

- The page title is 26 px bold (Large Title, emphasised), meeting titles
  22–26 px, body 13–14 px, captions 11 px. Nothing below 11 px carries
  information any more (the 10 px uppercase badges and save indicators went
  to 11 px sentence case).
- Stop moved from a pill floating at the bottom of the window to the top
  trailing corner, where Start is on the idle page.
- Secondary controls (regenerate, summary options, transcribe again) moved
  behind or after the content they act on.
- The content column is `window − 196 px sidebar − 64 px padding`, so a
  480 px window leaves ~220 px. The meeting pages now adapt to that; the
  sidebar itself does not collapse yet (see "Not done" in the audit).

## 2. How meeting tools structure live and post-meeting views

| Product                 | Pattern                                                                                                                                                                                                                       | Source                                                                                                                                                                                                                                                                                                                                            |
| ----------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Granola                 | The note is the primary surface; the transcript is demoted to a panel you open, with search and copy. Typed notes steer the AI summary; a template dropdown regenerates the enhanced note.                                    | [AI UX Playground teardown](https://aiuxplayground.com/teardowns/granola/meeting-notes), [Granola blog](https://www.granola.ai/blog/note-taking-methods-for-work-meetings) (secondary / primary)                                                                                                                                                  |
| Otter                   | Conversation page: transcript with playback controls; a right-hand panel holds Otter Chat, the outline and comments. Words highlight as the audio plays and clicking one seeks. In-conversation search steps through matches. | [Otter Help: Conversation Page Overview](https://help.otter.ai/hc/en-us/articles/5093228433687-Conversation-Page-Overview) (primary, read via search excerpt; the page itself returned 403), [CSU quick-start guide](https://www.chhs.colostate.edu/atrc/wp-content/uploads/sites/25/2023/02/Otter.ai-Quick-Start-Guide-Jan-2021.pdf) (secondary) |
| Fireflies               | Three zones: filters/insights, summary + notes + action items in the centre, transcript and AskFred chat beside it. Every transcript line has a speaker and a timestamp; clicking a line seeks. Chat answers cite timestamps. | [GoTranscript walkthrough](https://gotranscript.com/public/review-search-and-share-meeting-notes-in-fireflies), [Whipscribe profile](https://whipscribe.com/tools/fireflies) (secondary)                                                                                                                                                          |
| Apple Voice Memos/Notes | Transcript text highlights in step with playback; tapping/clicking a word moves playback there; transcripts are searchable.                                                                                                   | [Cult of Mac](https://www.cultofmac.com/how-to/audio-to-text), [Laxis](https://www.laxis.com/blog/how-to-transcribe-voice-memos/) (secondary)                                                                                                                                                                                                     |

No usable source was found for tl;dv, Notion AI meeting notes or the
Zoom/Teams recap layouts in the time available; they are not relied on here.

**What the products agree on**

1. **Summary/notes first, transcript second.** The transcript is evidence,
   not the reading surface.
2. **The transcript is tied to the audio**: a timestamp per line, click to
   seek, the current line highlighted.
3. **AI Q&A lives beside the content** on wide layouts, not below it, so a
   question can be asked while reading.
4. **Regeneration is a quiet control** next to the summary (a template
   menu), not the headline of the card.
5. **Speaker labels are small and typographically subordinate** to what was
   said.

**For Fısıltı**

- Detail order is now title → summary → (chat) → notes → transcript with its
  player. The player sits inside the transcript section because it plays
  that text, and sticks to the top while the lines scroll.
- On a wide window (content container ≥ 64 rem) "Ask this meeting" moves
  into a sticky side column, as in Otter and Fireflies.
- In the summary card the summary is first; Regenerate is a ghost button in
  the card header, and the provider note and options are a footer.
- Speaker labels are 11 px semibold sentence case instead of uppercase.
- Not adopted: word-level highlight (segments are the unit the backend
  provides), search inside a transcript, timestamp citations in chat
  answers. They are features, and this pass was polish. Listed in the audit.

## 3. Responsive patterns for a desktop window

| Finding                                                                                                                                                                                                                                            | Source                                                                                                                        |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| `@media` measures the viewport; `@container` measures an ancestor with `container-type`. `inline-size` is the usual choice. Page structure stays with media queries, component internals with container queries.                                   | [MDN: CSS container queries](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Containment/Container_queries) (primary) |
| A query silently does nothing when no ancestor declares `container-type`; pointer and reduced-motion preferences still need `@media`.                                                                                                              | [MDN: CSS container queries](https://developer.mozilla.org/en-US/docs/Web/CSS/Guides/Containment/Container_queries) (primary) |
| WCAG 1.4.10 Reflow (AA): content must work at 320 CSS px wide without scrolling in two dimensions; tables, diagrams and toolbars are excepted. Techniques: stack into one column, let long strings wrap, put tables in their own scroll container. | [W3C: Understanding Reflow](https://www.w3.org/WAI/WCAG22/Understanding/reflow.html) (primary)                                |

**For Fısıltı**

- The app has a fixed 196 px sidebar, so viewport breakpoints are wrong by
  ~260 px: `md:` (768 px viewport) fired when the content was only ~508 px
  wide. Every meeting breakpoint is now a container query on the page
  wrapper (`@container` in `MeetingSettings.tsx`).
- The root font size is 14 px, so `rem` breakpoints are 14 px units:
  `@[44rem]` = 616 px (live notes + transcript side by side),
  `@[64rem]` = 896 px (detail gets its chat column, window ≈ 1160 px+).
- Rows that hold a title and actions use `flex-wrap`, so they stack instead
  of clipping. Markdown tables keep their own horizontal scroller.

## 4. Accessibility (WCAG 2.2)

| Finding                                                                                                                                                                         | Source                                                                                                                                                               |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1.4.3 Contrast (AA): 4.5:1 for normal text, 3:1 for large text (≥ 18 pt, or 14 pt bold). Placeholder text is covered; disabled controls are exempt.                             | [W3C: Understanding Contrast (Minimum)](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html) (primary)                                                 |
| 2.4.11 Focus Not Obscured (AA): a focused control must not be entirely hidden by author content such as a sticky header. Usual fix: `scroll-margin-top` / `scroll-padding-top`. | [Deque: WCAG 2.2 updates](https://dequeuniversity.com/resources/wcag-2.2/), [AccessProof](https://access-proof.com/blog/wcag-2-2-new-criteria-explained) (secondary) |
| 2.5.8 Target Size (AA): 24×24 CSS px, with a spacing exception.                                                                                                                 | [Deque: WCAG 2.2 updates](https://dequeuniversity.com/resources/wcag-2.2/) (secondary)                                                                               |
| Empty states should say what the status is, teach what the area will hold, and offer a way to the key task.                                                                     | [NN/g: Designing Empty States in Complex Applications](https://www.nngroup.com/articles/empty-state-interface-design/) (primary)                                     |

Measured against the tokens in `src/App.css` (my arithmetic, WCAG relative
luminance):

| Text token              | On           | Ratio | Verdict for 11–13 px text |
| ----------------------- | ------------ | ----- | ------------------------- |
| `faint` #a1a1a6 (light) | #f5f5f7 page | ≈ 2.4 | fails 4.5:1               |
| `sub` #6e6e73 (light)   | #f5f5f7 page | ≈ 4.7 | passes                    |
| `amber-500` #f59e0b     | #ffffff card | ≈ 2.1 | fails                     |
| `emerald-500` #10b981   | #ffffff card | ≈ 2.5 | fails                     |
| `faint` #6e6e73 (dark)  | #1e1e20 page | ≈ 3.3 | fails                     |
| `sub` #98989d (dark)    | #1e1e20 page | ≈ 5.9 | passes                    |

**For Fısıltı**

- Informational text on the meeting screens that used `text-faint`,
  `text-amber-500` or `text-emerald-500` now uses `text-sub` (dates,
  timestamps, "no summary", the "summary leaves your device" note, the save
  indicator). Placeholders still use `faint`: changing that is a token change
  for the whole app, left for a separate decision.
- The elapsed-time counter was inside `role="status"`, which is a live
  region: a screen reader would read it every second. It is `role="timer"`
  now.
- Transcript rows have `scroll-margin-top` so a focused timestamp is not
  left under the sticky player; timestamp buttons are ≥ 24 px tall.
- Keyboard: opening a meeting focuses the back control, Escape goes back
  (unless a field or dialog is using it), and focus returns to the row the
  meeting was opened from.
- `prefers-reduced-motion` stops the recording dot's pulse and the chat's
  smooth scrolling.
- The first-run empty state says what the page holds and names the two ways
  in (Start, Import / drop a file), which are the buttons directly above it.

## 5. Right-to-left

| Finding                                                                                                                                             | Source                                                                                                     |
| --------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| Flip controls that show progress (sliders, progress bars) and controls that navigate in a fixed order (back). Never reverse the digits of a number. | [HIG Right to left](https://developer.apple.com/design/human-interface-guidelines/right-to-left) (primary) |
| Flip icons that show forward/backward motion; do not flip checkmarks, logos or real-world objects such as a pencil.                                 | [HIG Right to left](https://developer.apple.com/design/human-interface-guidelines/right-to-left) (primary) |
| Align a paragraph by its own language; Arabic next to uppercase Latin looks too small, because Arabic has no capitals.                              | [HIG Right to left](https://developer.apple.com/design/human-interface-guidelines/right-to-left) (primary) |

**For Fısıltı**

- `Markdown.tsx` used physical properties (`pl-5`, `border-l-2`, `text-left`,
  `mr-1.5`); they are logical now (`ps-5`, `border-s-2`, `text-start`,
  `me-1.5`), so summaries and chat answers indent from the correct side.
- The audio slider's filled track was painted left-to-right while the range
  input itself flips in RTL; the fill now follows the document direction.
- The back chevron and the send icon flip; the pencil, sparkle and copy
  icons do not.
- Uppercase labels were removed from the meeting screens, which also removes
  the Latin-capitals-next-to-Arabic imbalance.
