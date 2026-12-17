# Commit Rules

## Header (subject)

- Length: 5–7 words.
- English only, all letters lowercase (no capital letters, even at the start).
- No trailing period.

## Body

- One continuous paragraph, about 4 lines of wrapped text (roughly 70–75 characters per line).
- No bullet points or any kind of list — plain prose only.
- Do not break the text into separate lines per thought; let lines wrap naturally as one flowing paragraph.
- Answers "what changed" and "why", written in the imperative mood.
- Describe the essence of the change: what behavior changes and why it matters, rather than narrating implementation mechanics.
- Write as if introducing a brand-new change; never mention earlier attempts, failed approaches, or that something already existed (avoid wording like "keep", "still", or "again").

## Example

```
add retry handling for api requests

Add retry logic to the API client so transient network failures are
handled gracefully. Exponential backoff keeps remote services from
being hammered while requests recover. Existing successful paths stay
unchanged, and tests cover retry limits and final error propagation.
```

# README Rules

## Feature overview

- Keep the feature list near the top brief and user-facing, like a cover: no detailed technical implementation notes.
- Mention observable behavior only (for example, "that animation syncs with the monitor and runs at a steady 60 fps").
- Move timers, DWM details, Win32 calls, and similar implementation notes to the "How it works" section.
