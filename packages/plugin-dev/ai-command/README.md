# AI Command

An optional Super Productivity plugin: type or dictate a request ("call the
plumber tomorrow", "move these to Friday", "plan my day", "what's overdue?")
and an AI model proposes changes to your tasks. You review and apply them, or
turn on "Apply without review" for small, clearly named changes.

Design and rules: [`docs/plans/2026-10-31-ai-plan-today.md`](../../../docs/plans/2026-10-31-ai-plan-today.md).

## Supported providers

- **Anthropic (Claude)** (`api.anthropic.com`)
- **OpenAI** (`api.openai.com`)
- **Google Gemini** (`generativelanguage.googleapis.com`)
- **OpenRouter** (`openrouter.ai`)
- **Groq** (`api.groq.com`)
- **DeepSeek** (`api.deepseek.com`)
- **Custom (OpenAI-compatible / Ollama)** (any `http://` or `https://` `/chat/completions` base URL)

API keys are stored per provider in device-local secret storage and are never
synced across devices.

## What it sends

Only when you send a request: the request, the logical day and free time,
project and tag names, and the tasks relevant to the request under short
aliases: title, done state, estimate, time spent, day, deadline, priority,
project, tags, parent, and whether it repeats or has a time or reminder. Never notes,
attachments or task ids. The settings screen shows the exact JSON. Requests go
straight from this device to the provider you chose; your API keys and settings
stay on this device and are never synced.

## Layout

- `src/core/`: pure logic shared by the panel and the eval (context, prompt,
  providers, validation, auto-apply rules, apply, descriptions). Unit-tested.
- `src/ui/`: the side panel (iframe). `app.ts` is the view state machine.
- `src/plugin.ts`: runs in the app; holds the keys and settings, registers the
  shortcut and tracks the current task.
- `src/eval/`, `eval/cases.json`: the Phase 0 eval.

## Commands

```bash
npm run build      # dist/: manifest.json, plugin.js, index.html (inlined), icon.svg
npm test           # core specs (node --test)
npm run typecheck
ANTHROPIC_API_KEY=... npm run eval                                  # default provider/model
EVAL_PROVIDER=openai OPENAI_API_KEY=... EVAL_MODELS=gpt-5.4-mini npm run eval
EVAL_PROVIDER=gemini GEMINI_API_KEY=... EVAL_MODELS=gemini-2.5-flash npm run eval
EVAL_PROVIDER=custom EVAL_BASE_URL=http://localhost:11434/v1 EVAL_MODELS=qwen2.5:14b npm run eval
```

The eval makes real, billed requests: about 17 per model, plus one retry per
unreadable answer. It reports per model how many cases matched, how many
answers were valid on the first try, and p50/p90 latency. A failed case that would have
applied without review is listed as unsafe. Don't turn on apply without review
for a model with unsafe cases; nothing enforces this.
