# Bot Bundles, Tools, and Orders Reference

This document lists every field in GucciBot's `BotBundle` JSON format, every built-in MCP tool a bot can call, and every inline order a bot can emit in chat.

---

## 1. `BotBundle` JSON Schema

Source of truth: [`rust/core/src/bundle.rs`](../rust/core/src/bundle.rs)

Use a `BotBundle` in **New Bot → Import bundle…** (paste JSON or pick a `.json` file), export one from **Bot settings → Bot Profile → Export bundle**, or pass the same shape to the `create_bot` MCP tool.

### Top-level keys

| Key | Type | Required | Default | Notes |
|---|---|---|---|---|
| `version` | `number` | Yes (omittable in `create_bot`) | `1` in `create_bot` | Must be `1`. |
| `name` | `string` | Yes | — | Non-empty. Tidied (brackets/quotes stripped, max 30 graphemes) and must be unique. |
| `tag` | `string` | No | `""` | Short sidebar label (single line, max 32 graphemes). |
| `job` | `string` | No | `""` | Multi-line description of who the bot is, its purpose, and what it should avoid. |
| `voice` | `string` | No | `""` | Voice name. Empty picks an unused everyday voice automatically. |
| `model` | `string \| null` | No | `null` | Model ID (see `list_models`). `null` inherits the current bot's model. |
| `reasoning` | `string \| null` | No | `null` | Optional reasoning effort supported by the model. |
| `appearance` | `object \| null` | No | `null` | `{ "shape": 0..7, "color": 0..9 }`. `null` picks an unused color. |
| `rules` | `BundleRule[]` | No | `[]` | Rules for the bot. Machine-specific `Always allow` allowances are never exported. |
| `skills` | `BundleSkill[]` | No | `[]` | Bot-owned skills installed atomically into the bot's library. |
| `rounds` | `BundleRound[]` | No | `[]` | Scheduled rounds. **Always installed paused (`paused: true`)** on import. |

### `rules[]` (`BundleRule`)

| Key | Type | Required | Default | Notes |
|---|---|---|---|---|
| `text` | `string` | Yes | — | Non-empty rule text. |
| `isOn` | `boolean` | No | `true` | Also accepts `is_on`. `false` keeps the rule in the list, turned off. |
| `kind` | `"remember" \| "askFirst" \| "allowAutomatically" \| null` | No | `null` | `null` infers kind from the rule's wording. |

### `skills[]` (`BundleSkill`)

| Key | Type | Required | Notes |
|---|---|---|---|
| `name` | `string` | Yes | Lowercase ASCII `[a-z0-9_-]`, unique, `!= "notion"`, max 80 chars, cannot collide with an existing skill. |
| `body` | `string` | Yes | Non-empty skill instructions, max 64 KB (`65536` bytes). |

### `rounds[]` (`BundleRound`)

| Key | Type | Required | Default | Notes |
|---|---|---|---|---|
| `name` | `string` | Yes | — | Non-empty display name for the round. |
| `source` | `Source` | Yes | — | `"activity"`, `"watched"`, `"pullRequests"`, `"usage"`, or `{ "task": "<prompt or /skill>" }`. |
| `minutes` | `number` | No | `60` | Interval in minutes (must match `schedule` when `schedule` is set: `60` hourly, `1440` daily, `10080` weekly). |
| `schedule` | `Schedule \| null` | No | `null` | Optional clock schedule: `{ "kind": "hourly", "minute": 0..59 }`, `{ "kind": "daily", "hour": 0..23, "minute": 0..59 }`, or `{ "kind": "weekly", "weekday": "Monday", "hour": 0..23, "minute": 0..59 }`. |
| `weekday` | `Weekday \| null` | No | `null` | `"Sunday"` through `"Saturday"`. Used when `schedule` is `null` for weekly 9:00 AM schedules. |
| `runIn` | `"chat" \| "thread"` | No | `"chat"` | Also accepts `run_in`. `"chat"` posts the round report in chat; `"thread"` keeps it in the round's thread unless it fails. |

---

## 2. Built-in MCP Tools (Direct Runners)

Source of truth: [`rust/core/src/direct/tools.rs`](../rust/core/src/direct/tools.rs), [`rust/core/src/direct/rounds.rs`](../rust/core/src/direct/rounds.rs), [`rust/core/src/direct/secrets.rs`](../rust/core/src/direct/secrets.rs)

### Fleet & Bot Management

| Tool | Chat | Round | Arguments | What it does |
|---|---|---|---|---|
| `list_bots` | Yes | Yes | `{}` | Lists local bots (`id`, `name`, `tag`, `jobPreview`, `model`, `voice`, `isOnTeam`, `ruleCount`, `skillCount`, `roundCount`, `lastActivityAt`). |
| `read_bot` | Yes | Yes | `{ "bot": "<id or name>" }` | Reads full `job`, non-allowance `rules`, `ownedSkills`, `rounds`, `model`, `voice`, and `lastActivityAt`. |
| `read_bot_chat` | Yes | Yes | `{ "bot": "<id or name>", "limit"?: 1..50 }` | Read-only recent transcript (default 24 lines, max 50, truncated to 1000 chars per line). Never wakes or messages the target bot. |
| `list_models` | Yes | Yes | `{}` | Lists available models (`id`, `name`, `provider`). |
| `create_bot` | Yes | No | `BotBundle` object (`version` optional) | Creates a bot directly with rounds installed paused and returns its `BotDetail` without switching away from the calling bot. |
| `stop_bot` | Yes | No | `{ "bot": "<id or name>" }` | Interrupts another local bot's active turn and returns a `StopReceipt`. |

### Per-Bot Notebook

| Tool | Chat | Round | Arguments | What it does |
|---|---|---|---|---|
| `save_note` | Yes | Yes | `{ "text": "...", "topic"?: "...", "labels"?: ["..."] }` | Saves a durable note in `<bot_folder>/notes.json` (upserts case-insensitively when `topic` is set; max 200 notes, 4 KB each). |
| `find_notes` | Yes | Yes | `{ "query"?: "...", "label"?: "...", "limit"?: 1..50 }` | Searches saved notes newest-first (default limit 20). |
| `remove_note` | Yes | Yes | `{ "note": "<id or topic>" }` | Deletes a note by ID or topic. |

### Skills, Shell, Vault & Rounds

| Tool | Chat | Round | What it does |
|---|---|---|---|
| `use_skill` | Yes | No | Lists or reads the bot's enabled/owned skills (`{ "name"?: "..." }`). |
| `run_command` | Yes | Yes | Runs a shell command through GucciBot's permission gate. |
| `run_with_secrets` | Yes | Yes (if Vault granted) | Runs a command or approved HTTPS GET using linked Vault secret names without exposing values. |
| `request_secret` | Yes | Yes (if Vault granted) | Prompts the user mid-turn to save and link a named secret in Vault. |
| `round_progress` | No | Yes | Tracks independent checklist items (`items`, `done`, `blocked`) inside a round. |
| `round_no_update` | No | Yes (scheduled) | Finishes a scheduled round quietly without notifying the user when nothing changed. |
| `round_report_failure` | No | Yes | Records an explicit failure reason while keeping the round report. |
| `continue_thread` | No | Yes (if granted) | Resumes a T3 Code thread that stopped with an error. |
| `review_sources` | No | Yes (Project mode) | Runs up to 16 read-only reviewers on supplied text excerpts. |

When connected to T3 Code, chat bots also receive T3 Code tools (`t3_project_list`, `t3_thread_launch`, `t3_thread_list`, `t3_thread_read`, `t3_thread_update`, `t3_pending_request`, or fallback `t3_code`).

---

## 3. Inline Chat Orders

Source of truth: [`rust/core/src/orders.rs`](../rust/core/src/orders.rs)

Bots emit these on their own line in interactive chat replies:

- **Threads:** `(tell THREAD_ID)`, `(tell THREAD_ID on ENV_ID)`, `(watch THREAD_ID)`, `(back)`
- **Bots:** `(send NAME)`, `(read NAME)`, `(switch NAME)`, `(new bot NAME: JOB)`, `(delete NAME)`
- **Self settings:** `(name NEW NAME)`, `(tag TEXT)` / `(tag)`, `(icon ADDRESS)`, `(voice NAME)`, `(speed N)`
- **Rules (user-approved):** `(rule add TEXT)`, `(rule edit N: TEXT)`, `(rule remove N)`, `(rule on N)`, `(rule off N)`
- **Skills & Vault (user-approved):** `(save skill NAME)`, `(secret NAME: why)`
- **User prompts & info:** `(ask QUESTION | OPT 1 | OPT 2)`, `(ask several: QUESTION | OPT 1 | OPT 2)`, `(usage)`
- **Integrations:** `(mail SEARCH)`, `(email ADDR, ADDR)`, `(notion)`

---

## 4. Example Bot Bundle: Schema Watcher

A ready-to-import test bundle lives at [`docs/examples/schema-watcher.bot.json`](./examples/schema-watcher.bot.json).

What it does:
1. Inspects `rust/core/src/bundle.rs`, `rust/core/src/direct/tools.rs`, `rust/core/src/direct/rounds.rs`, and `rust/core/src/orders.rs` for newly added `BotBundle` keys, MCP tools, or inline orders.
2. Uses its Notebook (`find_notes` / `save_note` with topic `last-schema-check`) to remember the last-checked commit and known keys.
3. Appends any new keys or tools to your Notion doc using `(notion)` in chat (or reports them in a scheduled round, staying quiet with `round_no_update` when nothing changed).

To test it:
1. Open **New Bot → Import bundle…** in GucciBot and select [`docs/examples/schema-watcher.bot.json`](./examples/schema-watcher.bot.json).
2. Attach your GucciBot repo folder under **Bot settings → Bot Profile** (or tell it the repo path in chat).
3. Tell it which Notion page title to append to, then run `/check-schema` (or unpause its **Daily schema check** round in **Rounds**).
