# Meeting Chat Implementation Plan

**Goal:** Let a user ask questions about one meeting and get grounded answers from its transcript, notes and summary.

**Status:** Proposal, not implemented yet.

**Recommended defaults:**

- Chat lives in a bottom floating bar in the meeting view, not in a fourth tab.
- The bar combines the composer with a preview of the last answer. Expanding it opens the full conversation history.
- It reuses the existing OpenAI-compatible endpoint, model and key from Summary settings. No second provider setup.
- Chat history is stored locally in a sidecar file beside the meeting, `<meeting-stem>.chat.json`.
- Answers wait for the full reply in v1. No token streaming yet.

---

## Scope

### In v1

- Ask free-form questions about the currently open meeting from any meeting tab.
- Keep the transcript visible while asking; no separate Chat tab hides it.
- Show the last assistant answer in the bar as a compact preview.
- Expand the bar into a conversation panel with the full last answer and previous messages.
- Answer only from that meeting's transcript, notes and summary.
- Show timestamps as `[MM:SS]` references when the transcript is used.
- Keep a per-meeting conversation, with Clear chat.
- Work with OpenRouter, Ollama or any OpenAI-compatible `/chat/completions` endpoint already configured for summaries.
- English and Spanish UI strings.

### Out of v1

- Questions across multiple meetings or the whole library.
- Web search, tools or outside knowledge.
- Editing the transcript, notes or summary from chat.
- Chatting during a live recording; this starts with finished meetings.
- Streaming token output.
- Clickable timestamp citations that seek the audio.
- A separate full-height Chat tab or chat page.

---

## User experience

1. Open a meeting. The tabs stay `Transcript`, `Notes` and `Summary`.
2. A floating chat bar sits at the bottom of the meeting column, matching the reading width. It uses the normal large radius, border and small shadow so it reads as a floating surface. It is a layout child below the scroll area, not an overlay covering transcript lines.
3. With no conversation yet, the bar is a single compact row: input with "Ask about this meeting…" and a Send button.
   - Enter sends, Shift+Enter inserts a newline.
   - The input grows up to about three lines.
   - Send is disabled when the input is empty or a chat request is already running.
4. After an exchange, the bar shows a preview of the last assistant answer above the composer.
   - Short answers are shown in full.
   - Long answers show the first two or three lines or about 200 characters, then an ellipsis and an Expand control.
   - The preview preserves timestamp references as plain text.
5. Expanding the bar opens a panel anchored above it, over the upper meeting content:
   - Same width as the reading column, with a maximum height of about 65 percent of the meeting view.
   - Shows the complete last answer, rendered as Markdown, and all earlier messages.
   - Has a small header with "Meeting chat", Clear chat and Close controls.
   - Scrolls independently; the composer stays in the bar below it.
   - Sending a question while expanded appends the question and scrolls the panel to the newest row.
6. On send, the question appears in the preview area, or at the bottom of the open panel, with a "Thinking…" row.
7. The assistant answer appears as rendered Markdown, using the same `TextView` component as the summary. Complete formatting is shown in the expanded panel; the bar preview is plain text.
8. On failure, the question stays visible with an inline error and a Retry button. The failed exchange is not saved.
9. `Clear chat` lives in the expanded panel header when the conversation has messages. It asks for inline confirmation, then removes the conversation and its sidecar file.
10. If the summary endpoint or model is missing, the bar shows a setup hint and an `Open Settings` button that routes to Settings -> Summary.
11. If the meeting has no transcript, notes or summary, the bar disables the composer and explains that there is nothing to ask about yet.
12. Switching between Transcript, Notes and Summary keeps the bar in place. Switching meetings collapses the conversation panel and loads that meeting's last answer preview if it has history. A running answer stays attached to the meeting that asked the question.

---

## Design decisions

### Floating bar instead of a fourth tab

- Keeping the existing three tabs avoids crowding the meeting header and keeps the transcript visible while asking questions, which is the main use case.
- The bar shows the last answer at a glance and hides older messages until expanded, matching the calm, minimal surface style.
- The expanded panel is temporary history, not a permanent route. Closing it returns to the meeting with the bar still showing the last answer.
- The bar belongs to the meeting view only; Welcome, Settings and the live recording view do not show it.

### Bar behavior and layout

- Build one shared `MeetingChat` view for both alternatives. It owns the pill, bar, last-answer preview, history panel, composer, pending state and sidecar thread.
- The two alternatives are resting states of that same view, not separate components:
  - **Always-visible bar:** resting state is the full bar.
  - **Compact Ask pill:** resting state is the pill; expanding changes the state to the same full bar used by the first alternative.
- The expanded bar in the pill alternative must render the exact same preview, history, composer and controls. Only the minimize control differs, because the pill alternative needs a way back to its resting state.
- History expansion is another boolean on the same component. It does not create a separate panel component or duplicate the last-answer card.
- The mockup duplicates the markup only to show both alternatives side by side. The implementation must not.
- The bar is the last child of the centered meeting column, below the scrollable body. It does not cover content and needs no dynamic transcript padding.
- Collapsed height stays small: one composer row before any conversation, then a bounded preview above the composer after an answer.
- Preview text comes from the last assistant message. Strip Markdown formatting for the compact preview and keep `[MM:SS]` references; render full Markdown in the expanded panel.
- The expanded panel is positioned above the bar inside the meeting column, with a border and shadow. It closes with its Close button or by collapsing the same toggle. It is not a separate window.
- Use the existing radius scale: the bar and panel use the 12px large radius, hairline border and small shadow; keep spacing on the 4/8/12/16/24 scale.
- Focus management: clicking the composer or expanding focuses the input where appropriate; the Expand toggle exposes an accessible label and expanded state.

### Connection reuse

- Use `config.summary.base_url`, `model` and `api_key` unchanged. Saved configs keep working.
- The Settings section currently called `Summary` should become `Summary and chat`, and its connection description should say the endpoint is used for both.
- Keep the config field name `summary`; do not migrate saved config files for this feature.
- The existing summary setup presets (`OpenRouter`, `Ollama`) remain valid for chat.

### Context and grounding

- Read the meeting file again when a question is sent, so new notes, transcript edits and a generated summary are included.
- Context order:
  1. Title, when present.
  2. Summary, when present, marked as an existing summary rather than a transcript quote.
  3. Notes, with timestamps.
  4. Transcript, one line per entry in the existing `[MM:SS] Speaker: text` format.
- System prompt rules:
  - Answer only from the provided meeting record.
  - Cite transcript moments with `[MM:SS]` when using them.
  - Do not invent decisions, names, dates or action items.
  - If the record does not answer the question, say so plainly.
  - Answer in the language of the user's question.
  - Reply in Markdown, with no em dashes.
- The request carries one system message with these rules and the meeting context, then the recent conversation, then the new user question.
- Send the last 12 messages of history (6 exchanges) to the model to bound prompt growth. The full conversation stays in the sidecar and UI.
- V1 sends the full meeting context, the same way summaries do. Do not silently truncate the transcript. If a model rejects the context size, show the endpoint error. Chunking or retrieval can be a later feature if long meetings need it.

### Request client refactor

`src/summarize/request.rs` already owns endpoint normalization, bearer auth, timeout, error detail extraction and response parsing. Extract the transport into a shared module so chat does not duplicate it:

- New `src/llm/` module with a `chat_completion(settings: &SummaryConfig, messages: &[serde_json::Value], temperature: f32) -> Result<String, LlmError>` style entry point.
- `LlmError` distinguishes transport failure, non-2xx HTTP status, unreadable JSON and empty/missing content, so callers keep their own localized messages.
- Refactor `src/summarize/request.rs` to use it. Existing summary prompts, request shape and user-facing summary errors must stay the same.
- `src/summarize/tests.rs` already has a local TCP mock server. Keep it green and add a `src/llm` test only for behavior that is not already covered.

### Chat module

New pure-logic module `src/chat/`:

- `ChatMessage { role: ChatRole, content: String }` with `ChatRole::User | Assistant`, serializable for the sidecar.
- `ChatThread { messages: Vec<ChatMessage> }` plus helpers for push, trim-to-history, last assistant message and clear.
- `context(meeting: &Meeting) -> String` builds the title, summary, notes and transcript block.
- `system_prompt(meeting: &Meeting) -> String` contains the grounding rules and the context.
- `build_messages(meeting: &Meeting, history: &[ChatMessage], question: &str) -> Vec<Value>`.
- `ask(settings: &SummaryConfig, meeting: &Meeting, history: &[ChatMessage], question: &str) -> Result<String>` calls `src/llm` with a low temperature such as 0.2.
- A `has_context` check covers transcript, notes and a non-empty summary.
- A `preview(text: &str, max_chars: usize) -> String` helper produces the bounded plain-text bar preview and is unit tested.

### Storage

- Sidecar path: `<meeting-stem>.chat.json` beside `~/Documents/Tenca/<meeting-stem>.md`.
  - Add `session::chat_path(meeting: &Path) -> PathBuf` with a unit test.
  - `session::list_in` already ignores non-`.md` files, so the sidecar will not appear as a meeting or in search.
- File format:

```json
{
  "version": 1,
  "messages": [
    { "role": "user", "content": "What did we decide about hiring?" },
    { "role": "assistant", "content": "The team agreed to freeze hiring until Q2 [12:40]." }
  ]
}
```

- Load missing files as an empty thread. A malformed sidecar shows a notice and is not silently overwritten; clear chat can remove it.
- Save only completed user/assistant pairs. Pending and failed questions live in memory with their Retry state, so a crash never leaves an unanswered user message in the file.
- `delete_meeting` in `src/app/library.rs` removes the sidecar along with the `.md` and `.wav`. Rename already changes only the front matter title and keeps the same path.
- No changes to the meeting Markdown, exports, summary generation or library search.

---

## Implementation steps

### Task 1: Shared LLM transport

**Files:**
- Create: `src/llm/mod.rs`, `src/llm/tests.rs`
- Modify: `src/lib.rs`, `src/summarize/request.rs`

**Work:**
- Move endpoint building, agent setup, auth header, timeout and JSON/status parsing into shared helpers.
- Return structured `LlmError` variants and keep `src/summarize/request.rs` responsible for summary-specific prompts and translated summary error messages.
- Keep the existing `summary` behavior and tests passing.

**Validation:**
- `cargo test --lib summarize` via CI.
- Existing summary TCP mock test still verifies `/v1/chat/completions`, bearer auth, model and prompt.

### Task 2: Chat context, preview and request logic

**Files:**
- Create: `src/chat/mod.rs`, `src/chat/tests.rs`
- Modify: `src/lib.rs`

**Work:**
- Add `ChatRole`, `ChatMessage`, `ChatThread`, `context`, `system_prompt`, `build_messages`, `ask`, `has_context` and `preview`.
- Add mock-server tests that verify:
  - Context includes title, transcript lines with timestamps and speaker labels, notes and summary.
  - Empty sections are omitted.
  - The system message contains the citation and no-invention rules.
  - Messages are ordered system, recent history, user question.
  - History trims to the last 12 messages.
  - A mocked endpoint response becomes the assistant answer.
  - HTTP errors, unreadable responses and empty answers map to distinct `LlmError` paths.
  - Preview truncates long text at a word boundary with an ellipsis and leaves short answers intact.

### Task 3: Sidecar persistence and cleanup

**Files:**
- Create: `src/chat/store.rs` or storage functions in `src/chat/mod.rs`
- Modify: `src/session.rs`, `src/app/library.rs`

**Work:**
- Add `chat_path`, `load`, `save`, `remove` and `clear` helpers.
- Add tests for roundtrip, missing file, malformed JSON, version handling and deletion.
- Remove the sidecar in `delete_meeting`; do not touch summary or audio deletion behavior.

### Task 4: App state and chat actions

**Files:**
- Create: `src/app/chat.rs`
- Modify: `src/app/mod.rs`, `src/app/init.rs`, `src/app/library.rs`

**Work:**
- Do not add a `Tab::Chat`; tabs stay Transcript, Notes and Summary.
- Add state fields:
  - `chat_input: Entity<TextareaState>` created in `init.rs` with placeholder `tr!("Ask about this meeting…")`, auto-grow up to three lines and `submit_on_enter(true)`.
  - `chat_scroll: ScrollHandle` for the expanded conversation panel.
  - `chats: HashMap<PathBuf, chat::ChatThread>` for per-meeting threads.
  - `chat_expanded: bool` for the conversation panel; collapse when switching meetings.
  - `chat_pending: Option<ChatPending>` keyed by meeting path and question text.
  - `chat_error: Option<ChatFailure>` keyed by meeting path, question and localized/structured message.
  - Inline clear confirmation path.
- Subscribe to `InputEvent::PressEnter { shift: false, .. }` from the chat input to submit.
- On send: read the meeting in a background task, call `chat::ask`, then update only the original path's thread and save its sidecar. Keep one chat request in flight at a time.
- On completion: ignore the result if the meeting file disappeared; otherwise update the thread if the user is still on that meeting and notify.
- On open meeting: load the sidecar into `chats` if not loaded, clear the input draft for the newly opened meeting, collapse the panel and reset errors for it.
- On delete meeting: remove the chat map entry and pending state for that path in addition to removing the sidecar.
- On language change: refresh the chat input placeholder with `set_placeholder`.
- Do not call `cx.notify()` on cached children from parent render; use normal `Context::notify` after state changes.

### Task 5: Floating bar, expanded history and strings

**Files:**
- Create: `src/app/views/meeting_view/chat.rs`
- Modify: `src/app/views/meeting_view/mod.rs`
- Create: `assets/locales/en/chat.json`, `assets/locales/es/chat.json`
- Modify: `src/i18n.rs`

**Work:**
- Add a `chat` namespace to the i18n catalogue and register it in `NAMESPACES`.
- Render the one `MeetingChat` view as the last child of the meeting column in `meeting_view`, below the scrollable body, for every meeting tab. Do not create separate widgets for the always-visible bar and the Ask pill.
- Render:
  - Resting state: either the full bar or the compact Ask pill, driven by one presentation state on the shared view.
  - Composer row with input and Send button.
  - Last-answer preview area when history exists, with plain text and Expand toggle.
  - Expanded history panel with header ("Meeting chat", Clear chat, Close), Markdown assistant bubbles, user bubbles and the Thinking/error rows.
  - Setup state with Open Settings when the endpoint is unconfigured.
  - Nothing-to-ask state with disabled composer when the meeting has no context.
  - Inline clear confirmation.
- Keep the composer available in both collapsed and expanded states; keep panel scrolling separate from the transcript scroll.
- Use `TextView::markdown` for full assistant messages in the panel, with stable element ids including the meeting path and message index.
- Scroll the panel to the newest row after sending or receiving; do not move the transcript scroll while chatting.
- Add strings for the placeholder, Send, Expand, Collapse, preview states, Thinking, Retry, Clear chat, confirmation, Close, setup hint and errors in English and Spanish.
- Keep the three tabs and `src/app/views/meeting_view/header.rs` unchanged.

### Task 6: Settings copy and verification

**Files:**
- Modify: `assets/locales/en/summary.json`, `assets/locales/es/summary.json` (and `src/app/views/settings/mod.rs` or `summary.rs` if labels live there)

**Work:**
- Rename the summary section heading and description to mention chat, or add a short "Used for summaries and meeting chat" note without changing config keys.
- Run the pre-push checks: changed-file bracket balance, locale key and placeholder parity, no em dashes in user copy.
- Push a PR branch. CI is the compile and unit-test check; UI is not visually run-verified unless built on the MacBook.

---

## Expected files touched

- `src/chat/mod.rs`, `src/chat/tests.rs`, optional `src/chat/store.rs`
- `src/llm/mod.rs`, `src/llm/tests.rs`
- `src/summarize/request.rs`, `src/summarize/tests.rs`
- `src/session.rs`
- `src/lib.rs`
- `src/app/mod.rs`, `src/app/init.rs`, `src/app/library.rs`, `src/app/chat.rs`
- `src/app/views/meeting_view/mod.rs`, `src/app/views/meeting_view/chat.rs`
- `assets/locales/en/chat.json`, `assets/locales/es/chat.json`
- `src/i18n.rs`
- `assets/locales/en/summary.json`, `assets/locales/es/summary.json`
- Optional `release-notes/vX.Y.Z.md` when released

---

## Validation checklist

- [ ] Chat bar is visible on Transcript, Notes and Summary tabs and does not cover content.
- [ ] Tabs remain Transcript, Notes and Summary.
- [ ] Chat context includes transcript timestamps, speakers, notes, summary and title.
- [ ] Requests include system instructions, trimmed history and the new question.
- [ ] Bar preview shows the last answer, truncating long answers with an Expand control.
- [ ] Expanding shows the full last answer and all earlier messages with Markdown formatting.
- [ ] Collapsing returns to the meeting view with the last answer still previewed.
- [ ] Answers render Markdown; citations show as timestamps.
- [ ] Missing endpoint shows Open Settings and routes to Settings -> Summary.
- [ ] Empty meeting disables sending with an explanatory message.
- [ ] Pending state blocks duplicate sends and survives tab switches.
- [ ] Failed requests keep the question, show an error and offer Retry.
- [ ] Reopening a meeting reloads the sidecar thread and last-answer preview.
- [ ] Clearing chat removes both UI messages and sidecar.
- [ ] Deleting a meeting removes its sidecar.
- [ ] Existing summary generation and all `cargo test --lib` tests still pass.
- [ ] English and Spanish locale keys have matching placeholders.
- [ ] Light and dark themes, reading width, expanded panel height and long answers look correct in a local visual pass.

---

## Risks and tradeoffs

- **Vertical space:** The bar sits below the scroll area, so a tall preview reduces the transcript viewport. Keep the preview to two or three lines and let the expanded panel overlay the upper content only when the user asks for it.
- **Occlusion when expanded:** The history panel covers part of the meeting while open. It is temporary, closes with one control and leaves the composer visible, which is the intended tradeoff for keeping the tabs simple.
- **Discoverability:** A persistent bar is more discoverable than a hidden shortcut, but it is always present in meetings. If it feels heavy, a later option can collapse it to an Ask pill when idle.
- **Privacy:** The question and full meeting text are sent to the configured endpoint, just like summary generation. Make this clear in the expanded empty state and keep Ollama or a local endpoint fully supported.
- **Context length:** Long meetings can exceed a model's context window. V1 uses the full record and surfaces the endpoint error rather than silently dropping transcript lines. A later retrieval pass can be added without changing the chat storage format.
- **No streaming:** Users wait for the full answer. The request runs on the background executor, input stays responsive, and the 180 second timeout matches summary generation. Streaming can be added later behind the same `ask` result.
- **History growth:** Only the last 12 messages are sent to the model, while the full thread stays on disk and in the UI. Clear chat is the escape hatch.
- **Concurrency:** One request at a time avoids racing sidecar writes. Results update the originating meeting even if the user navigates away.
- **Data format:** A sidecar JSON file keeps the meeting Markdown unchanged. Corrupt files are reported, not silently rewritten, and deletion keeps files in sync.

---

## Open questions

1. **History persistence:** Recommend the sidecar file for v1. If chats should be ephemeral, drop Task 3 and keep `chats` in memory only.
2. **Settings naming:** Recommend renaming Settings -> Summary to Settings -> Summary and chat so users know the endpoint powers both.
3. **Always-visible bar:** Recommend keeping the composer visible in every meeting. If it feels too heavy, the alternative is a small Ask button that expands the bar on demand.
4. **Streaming:** Recommend deferring streaming until the basic question-and-answer flow is proven.
5. **Long meetings:** Recommend full context in v1, with retrieval or chunking as a later feature if real transcript sizes exceed model limits.
6. **Live meetings:** Confirm that chatting with an in-progress recording is out of scope for the first version.
