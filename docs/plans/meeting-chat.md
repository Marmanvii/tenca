# Meeting Chat Implementation Plan

**Goal:** Let a user ask questions about one meeting and get grounded answers from its transcript, notes and summary.

**Status:** Proposal, not implemented yet.

**Recommended defaults:**

- Chat is a fourth tab in the meeting view, next to Transcript, Notes and Summary.
- It reuses the existing OpenAI-compatible endpoint, model and key from Summary settings. No second provider setup.
- Chat history is stored locally in a sidecar file beside the meeting, `<meeting-stem>.chat.json`.
- Answers wait for the full reply in v1. No token streaming yet.

---

## Scope

### In v1

- Ask free-form questions about the currently open meeting.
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

---

## User experience

1. Open a meeting. The tabs become `Transcript`, `Notes`, `Summary`, `Chat`.
2. The Chat tab shows an empty state when there is no conversation:
   - Empty state copy: "Ask anything about this meeting. Answers use its transcript, notes and summary."
   - A muted hint makes the data path clear: "Your question and meeting text are sent to the endpoint configured in Settings."
3. The composer sits at the bottom: a multiline input that grows up to a few lines, with a Send button.
   - Enter sends, Shift+Enter inserts a newline.
   - Send is disabled when the input is empty or a chat request is already running.
4. On send, the user question appears immediately and an assistant bubble shows "Thinking…".
5. The assistant answer appears as rendered Markdown, using the same `TextView` component as the summary. User messages are plain text in a right-aligned bubble.
6. On failure, the question remains visible with an inline error and a Retry button. The failed exchange is not saved.
7. A small `Clear chat` action is available when the conversation has messages. It asks for inline confirmation, then removes the conversation and its sidecar file.
8. If the summary endpoint or model is missing, the Chat tab shows a setup message and an `Open Settings` button that routes to Settings -> Summary.
9. If the meeting has no transcript, notes or summary, the tab explains that there is nothing to ask about yet and disables the composer.
10. Switching tabs, meetings or routes keeps a running answer attached to the meeting that asked the question. It does not appear in another meeting.

---

## Design decisions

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
- `ChatThread { messages: Vec<ChatMessage> }` plus helpers for push, trim-to-history, clear.
- `context(meeting: &Meeting) -> String` builds the title, summary, notes and transcript block.
- `system_prompt(meeting: &Meeting) -> String` contains the grounding rules and the context.
- `build_messages(meeting: &Meeting, history: &[ChatMessage], question: &str) -> Vec<Value>`.
- `ask(settings: &SummaryConfig, meeting: &Meeting, history: &[ChatMessage], question: &str) -> Result<String>` calls `src/llm` with a low temperature such as 0.2.
- A `has_context` check covers transcript, notes and a non-empty summary.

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

### Task 2: Chat context and request logic

**Files:**
- Create: `src/chat/mod.rs`, `src/chat/tests.rs`
- Modify: `src/lib.rs`

**Work:**
- Add `ChatRole`, `ChatMessage`, `ChatThread`, `context`, `system_prompt`, `build_messages`, `ask` and `has_context`.
- Add mock-server tests that verify:
  - Context includes title, transcript lines with timestamps and speaker labels, notes and summary.
  - Empty sections are omitted.
  - The system message contains the citation and no-invention rules.
  - Messages are ordered system, recent history, user question.
  - History trims to the last 12 messages.
  - A mocked endpoint response becomes the assistant answer.
  - HTTP errors, unreadable responses and empty answers map to distinct `LlmError` paths.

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
- Modify: `src/app/mod.rs`, `src/app/init.rs`, `src/app/library.rs`, `src/app/mod.rs` state fields

**Work:**
- Add `Tab::Chat` and update selected-index mapping in `src/app/views/meeting_view/header.rs`.
- Add state fields:
  - `chat_input: Entity<TextareaState>` created in `init.rs` with placeholder and `submit_on_enter(true)`.
  - `chat_scroll: ScrollHandle`.
  - `chats: HashMap<PathBuf, chat::ChatThread>` for per-meeting threads.
  - `chat_pending: Option<ChatPending>` keyed by meeting path and question text.
  - `chat_error: Option<ChatFailure>` keyed by meeting path, question and localized/structured message.
  - Inline clear confirmation path.
- Subscribe to `InputEvent::PressEnter { shift: false, .. }` from the chat input to submit.
- On send: read the meeting in a background task, call `chat::ask`, then update only the original path's thread and save its sidecar. Keep one chat request in flight at a time.
- On completion: ignore the result if the meeting file disappeared; otherwise update the thread if the user is still on that meeting and notify.
- On open meeting: load the sidecar into `chats` if not loaded, clear the input draft for the newly opened meeting and reset errors for it.
- On delete meeting: remove the chat map entry and pending state for that path in addition to removing the sidecar.
- On language change: refresh the chat input placeholder with `set_placeholder`.
- Do not call `cx.notify()` on cached children from parent render; use normal `Context::notify` after state changes.

### Task 5: Chat tab UI and strings

**Files:**
- Create: `src/app/views/meeting_view/chat.rs`
- Modify: `src/app/views/meeting_view/mod.rs`, `src/app/views/meeting_view/header.rs`
- Create: `assets/locales/en/chat.json`, `assets/locales/es/chat.json`
- Modify: `src/i18n.rs`

**Work:**
- Add the `Chat` tab label and selected-index handling.
- Add a `chat` namespace to the i18n catalogue and register it in `NAMESPACES`.
- Render in `meeting_view`:
  - Chat rows in the scrollable body when `Tab::Chat` is selected.
  - Empty state with the settings button when unconfigured, or the nothing-to-ask message when the meeting is empty.
  - User bubbles, assistant Markdown via `TextView::markdown`, "Thinking…" row, error row with Retry.
  - Clear chat action with inline confirmation.
- Add the composer outside the scroll container, pinned under the conversation, so it stays visible while messages scroll.
- Use `chat_scroll` for the Chat tab body and scroll to the newest row after sending or receiving; keep the existing playback follow logic scoped to Transcript.
- Keep the audio card and other meeting header controls unchanged.
- Add strings for the tab, empty states, placeholder, Send, Thinking, Retry, Clear chat, confirmation, privacy hint and errors in English and Spanish.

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
- `src/app/views/meeting_view/mod.rs`, `src/app/views/meeting_view/header.rs`, `src/app/views/meeting_view/chat.rs`
- `assets/locales/en/chat.json`, `assets/locales/es/chat.json`
- `src/i18n.rs`
- `assets/locales/en/summary.json`, `assets/locales/es/summary.json`
- Optional `release-notes/vX.Y.Z.md` when released

---

## Validation checklist

- [ ] Chat context includes transcript timestamps, speakers, notes, summary and title.
- [ ] Requests include system instructions, trimmed history and the new question.
- [ ] Answers render Markdown; citations show as timestamps.
- [ ] Missing endpoint shows Open Settings and routes to Settings -> Summary.
- [ ] Empty meeting disables sending with an explanatory message.
- [ ] Pending state blocks duplicate sends and survives tab switches.
- [ ] Failed requests keep the question, show an error and offer Retry.
- [ ] Reopening a meeting reloads the sidecar thread.
- [ ] Clearing chat removes both UI messages and sidecar.
- [ ] Deleting a meeting removes its sidecar.
- [ ] Existing summary generation and all `cargo test --lib` tests still pass.
- [ ] English and Spanish locale keys have matching placeholders.
- [ ] Light and dark themes, reading width and long messages look correct in a local visual pass.

---

## Risks and tradeoffs

- **Privacy:** The question and full meeting text are sent to the configured endpoint, just like summary generation. Make this clear in the Chat empty state and keep Ollama or a local endpoint fully supported.
- **Context length:** Long meetings can exceed a model's context window. V1 uses the full record and surfaces the endpoint error rather than silently dropping transcript lines. A later retrieval pass can be added without changing the chat storage format.
- **No streaming:** Users wait for the full answer. The request runs on the background executor, input stays responsive, and the 180 second timeout matches summary generation. Streaming can be added later behind the same `ask` result.
- **History growth:** Only the last 12 messages are sent to the model, while the full thread stays on disk and in the UI. Clear chat is the escape hatch.
- **Concurrency:** One request at a time avoids racing sidecar writes. Results update the originating meeting even if the user navigates away.
- **Data format:** A sidecar JSON file keeps the meeting Markdown unchanged. Corrupt files are reported, not silently rewritten, and deletion keeps files in sync.

---

## Open questions

1. **History persistence:** Recommend the sidecar file for v1. If chats should be ephemeral, drop Task 3 and keep `chats` in memory only.
2. **Settings naming:** Recommend renaming Settings -> Summary to Settings -> Summary and chat so users know the endpoint powers both.
3. **Streaming:** Recommend deferring streaming until the basic question-and-answer flow is proven.
4. **Long meetings:** Recommend full context in v1, with retrieval or chunking as a later feature if real transcript sizes exceed model limits.
5. **Live meetings:** Confirm that chatting with an in-progress recording is out of scope for the first version.
