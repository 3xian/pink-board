# PinkBoard Agent API

**POST `/v1/tasks`** with the complete ordered task list. One request replaces the whole board. Omitted tasks disappear; `{"tasks":[]}` clears it. The list lives in memory, so republish it after a server restart. The agent does not need a long connection.

## Report a list

Inject `PINK_BOARD_TOKEN` from your secret store. It grants read and write access; never put it in a URL or log.

```sh
set +x
: "${PINK_BOARD_TOKEN:?Inject the server token}"
PINK_BOARD_URL="${PINK_BOARD_URL:-http://127.0.0.1:8787}"
printf 'Authorization: Bearer %s\n' "$PINK_BOARD_TOKEN" |
  curl -q -fsS --connect-timeout 5 --max-time 15 \
    -H @- -H 'Content-Type: application/json' \
    --data-binary '{"tasks":[{"id":"build:42","content":"Build the API","difficulty":"medium","progress":65,"completed":false,"model":"Astra 6.3","thinking_level":"High"}]}' \
    "${PINK_BOARD_URL%/}/v1/tasks"
```

The example targets a local server. Set `PINK_BOARD_URL` to your own HTTPS origin for a remote server. Both model fields are optional.

## Fields

Send 0–256 task objects, up to 1 MiB. Supply the required fields and no unrecognized fields.

| Field | Value |
| --- | --- |
| `id` | Unique in the list; 1–128 ASCII letters, digits, `.`, `_`, `:`, or `-`; not `.` or `..`. |
| `content` | Nonblank text, up to 512 Unicode scalar values; no controls except tab and line breaks. |
| `difficulty` | `easy`, `medium`, or `hard`. |
| `progress` | Integer 0–100. |
| `completed` | Boolean; true exactly when progress is 100. |
| `model` (optional) | Display label, e.g. "Astra 6.3", up to 64 Unicode scalar values. |
| `thinking_level` (optional) | Display label, e.g. "High", up to 24 Unicode scalar values. |

Each optional label must be nonblank with no leading or trailing whitespace or control characters. Casing is preserved. Omit either field or send `null` when unknown; missing labels are not returned or inferred.

## Results

- **200:** returns the accepted list. Authenticated `GET /v1/tasks` reads the current list.
- **401:** fix the token. **400/413/415/422:** fix the request; a legacy single-task body returns 422. Rejected requests do not change the board.
- **Timeout / 5xx:** check the current list and retry only the latest complete state with backoff. Use one publishing coordinator; concurrent reports do not merge.
