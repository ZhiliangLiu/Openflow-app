# 会话夹具

`openflow-v1.jsonl` 是 Openflow 线性记录日志的参考样本：header、用户与 assistant `item`、`openflowUserMessage` 自定义记录和 `session_info` 改名。它必须逐字节往返。

`pi-tree-v3.jsonl` 是旧版 `master` 树形 JSONL（Pi 0.85.1，version 3）的合成副本。它只用于证明外来会话文件在列表中为只读、打开返回 `agent.session_invalid`，且不被升级或改写。
