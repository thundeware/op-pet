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

## Example

```
add retry handling for api requests

Add retry logic to the API client so transient network failures are
handled gracefully. Exponential backoff keeps remote services from
being hammered while requests recover. Existing successful paths stay
unchanged, and tests cover retry limits and final error propagation.
```
