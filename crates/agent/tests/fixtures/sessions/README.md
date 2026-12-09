# Session fixtures

`openflow-v1.jsonl` is the reference sample of Openflow's linear record log: header, user and assistant `item` records, the `openflowUserMessage` custom record and a `session_info` rename. It must round-trip byte for byte.

`pi-tree-v3.jsonl` is a synthetic copy of the old `master` tree-shaped JSONL (Pi 0.85.1, version 3). It exists only to prove that a foreign session file is read-only in the list, that opening it returns `agent.session_invalid`, and that it is not upgraded or rewritten.
