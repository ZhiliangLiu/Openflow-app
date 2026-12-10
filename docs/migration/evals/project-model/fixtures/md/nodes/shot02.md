---
id: "shot02"
kind: "video-gen"
name: "转身"
params:
  duration: 5
  model: "video-preview"
  provider: "studio"
inputs:
  - role: "first-frame"
    target: "shot01/look-back"
  - role: "last-frame"
    target: "media:imports/elder.svg"
markers:
  - id: "turn-end"
    t: "3.8s"
    label: "转身定格"
  - id: "turn"
    start: "1s"
    end: "3s"
    label: "转身片段"
---

延续 @{script/s02}：@{linxiao/young} 缓缓转身。
参考 @{shot01/look-back} 的光线。
