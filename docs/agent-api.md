# PinkBoard Agent API

**POST `/v1/tasks`** with the complete ordered task list. Each request replaces your full list, not just the changed tasks. Omitted tasks disappear; `{"tasks":[]}` clears it. The list lives in memory, so republish it after a server restart. The agent does not need a long connection.

## Report a list

Inject `PINK_BOARD_TOKEN` from your secret store. It grants read and write access; never put it in a URL or log.

```sh
set +x
: "${PINK_BOARD_TOKEN:?Inject the server token}"
PINK_BOARD_URL="${PINK_BOARD_URL:-http://127.0.0.1:8787}"
printf 'Authorization: Bearer %s\n' "$PINK_BOARD_TOKEN" |
  curl -q -fsS --connect-timeout 5 --max-time 15 \
    -H @- -H 'Content-Type: application/json' \
    --data-binary '{"tasks":[{"id":"build:42","content":"Build the API","current_step":"Running integration tests","difficulty":"medium","progress":65,"completed":false,"model":"Astra 6.3","thinking_level":"High"}]}' \
    "${PINK_BOARD_URL%/}/v1/tasks"
```

The example targets a local server. Set `PINK_BOARD_URL` to your own HTTPS origin for a remote server. Keep `content` stable and refresh `current_step` as work advances, even if the percentage is unchanged.

## Fields

Send 0–256 task objects, up to 1 MiB. Supply the required fields and no unrecognized fields.

| Field | Value |
| --- | --- |
| `id` | Unique in the list; 1–128 ASCII letters, digits, `.`, `_`, `:`, or `-`; not `.` or `..`. |
| `content` | Nonblank text, up to 512 Unicode scalar values; no controls except tab and line breaks. |
| `current_step` (optional) | Activity shown in the progress bar. One line, no control characters, up to 100 Unicode scalar values after trimming. Missing, null, or blank clears it. |
| `difficulty` | `easy`, `medium`, or `hard`. |
| `progress` | Integer 0–100. |
| `completed` | Boolean; true exactly when progress is 100. |
| `model` (optional) | Display label, e.g. "Astra 6.3", up to 64 Unicode scalar values. |
| `thinking_level` (optional) | Display label, e.g. "High", up to 24 Unicode scalar values. |

The optional `model` and `thinking_level` labels must be nonblank with no leading or trailing whitespace or control characters. Casing is preserved. Omit either field or send `null` when unknown; missing labels are not returned or inferred.

## Results

- **200:** returns the accepted list. Authenticated `GET /v1/tasks` reads the current list.
- **401:** fix the token. **400/413/415/422:** fix the request; a legacy single-task body returns 422. Rejected requests do not change the board.
- **Timeout / 5xx:** check the current list and retry only the latest complete state with backoff. Use one publishing coordinator; concurrent reports do not merge.


## Optional private Dot publisher

Set a distinct random `PINK_BOARD_REPORT_TOKEN` (at least 32 printable ASCII
characters, with no spaces) on the server to enable `POST /v1/report`. When unset,
the endpoint is absent and the existing API is unchanged. Use this token only
for the report POST. It cannot read the board or events, or publish to
`/v1/tasks`. The existing token cannot publish to `/v1/report`.

Send the same complete-list body as above, but use `dot:`-prefixed task IDs with
a nonempty suffix. The server replaces just this Dot's list; an empty list
clears only its tasks. Existing `POST /v1/tasks` responses are unchanged;
legacy publishers cannot use the reserved prefix while reporting is enabled.
If a legacy publisher builds its list from `GET /v1/tasks`, exclude any rows
with the `dot:` prefix before posting to `/v1/tasks`.
Readers receive legacy tasks followed by Dot tasks, in input order. Both
lists remain in memory only. Stop the previous Dot publisher before cutover.

`204` acknowledges a report without returning board data. `409` means the new
list would breach the shared desktop limit (256 tasks or 1 MiB); nothing was
changed. Legacy posts retain priority: if a subsequent legacy update fills the
board, the Dot list stays in memory but is omitted from the feed until it fits
again. Drop completed tasks about 10 minutes after completion when preparing
the next report. Keep titles and steps brief; never include customer data
or credentials.
