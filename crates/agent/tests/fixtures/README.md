# Agent fixtures

`agent-automations.json` is a synthetic automation snapshot covering manual claims, nullable times, run statuses and unknown fields.

`tests/fixtures/sessions/openflow-v1.jsonl` is the reference Openflow linear record log: header, user and assistant items, a custom user-message record and a session name. It must round-trip byte for byte.

`tests/fixtures/sessions/pi-tree-v3.jsonl` is a synthetic copy of the previous `master` tree JSONL. It proves that foreign session files are listed read-only, opened as `agent.session_invalid`, never upgraded and never rewritten.
