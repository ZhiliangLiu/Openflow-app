# AGENTS.md — Writing documents under `docs/`

Rules for every document under `docs/`. The repository root `AGENTS.md` applies as well. A nested
`AGENTS.md` adds rules for its own directory; it must not contradict this file.

A document is the current truth about its subject. It has no edition, no past and no visible lifecycle.
A reader who joins today should learn what is true now, not what happened while the document was written.

## Forbidden metadata

None of the following appears in a document, in any form:

* A revision date, creation date, "last updated" line, document version number, or review date.
* A status: `初版`, `修订中`, `待审`, `定稿`, `最新版`, `WIP`, `draft`, `final`, `stable`, a contract readiness
  label (`契约草案`, `未冻结`, `已冻结`), or any other label that describes the document's own edition or
  readiness rather than its subject.
* A change log, revision history, "what's new", "changes in this version", or a before/after comparison
  of two designs.
* A TODO, `待补充`, `稍后更新`, commented-out text, or an empty section kept as a promise.

Git is the history. If a reader needs to know how something changed, `git log` answers it; the document
answers what is true.

Dates are allowed only when the date itself is a fact the reader needs: the observation date of a volatile
external fact (dependency release, star count, benchmark, license check), or a date that is part of a data
format. Put it next to that fact. Never use a date to tell the reader how fresh the document is.

## What may look like history

Some subjects are historical, and the document must describe them:

* **Old data formats and compatibility.** Write the current rule: "reading v1 upgrades it to v3 and keeps
  unknown fields." Do not narrate the sequence of migrations or when each one landed.
* **Behavior kept from `master`.** The migration documents must name the old app's behavior and data
  formats, because that is the contract the new code is checked against. This is subject matter, not
  document history. A comparison against `master` is allowed when it states a compatibility requirement;
  it must not narrate how the design evolved.
* **Released API versions.** A version identifier on a type, file format or protocol is content. A version
  number on the document itself is forbidden.
* **Deprecation.** Say what callers must do now and what the old form still has to support. Do not say
  when it was deprecated or who decided it.

## One source of truth

* One document owns one subject. Other documents link to it instead of copying it. Repeat a rule only
  where a reader may see one file and must be able to act on it.
* Do not keep two copies of the same content, two documents describing the same interface, or a summary
  elsewhere that can drift.
* When a document is replaced, delete it and update every link in the same change. Never keep `old/`,
  `v2/`, `deprecated/` copies or a section titled "previous version".
* Prefer a relative link to another document under `docs/`. Link to the code, test or external source that
  proves a claim instead of pasting it.

## Structure

* The title names the subject, not the action or the date: `Canvas save path`, not `Canvas save changes
  (2025-11)`.
* The opening paragraph says what the reader can do with the document and what it covers. Do not explain
  why the document exists or how it was produced.
* Make clear what the document specifies: current behavior, a required target, a reference or a process
  rule. Do not describe a plan in the present tense or current behavior in the future tense.
* State requirements once, in the section that owns them. Use 必须 for requirements, 是 for current
  behavior and 可以 for choices (`must`/`is`/`may` in English). Avoid 应该, 可能 and 计划 in a
  specification; an undecided point goes to an explicit open-questions section with the options and the
  owner.
* Every claim a reader may doubt needs a checkable source: path and symbol, command, test or link. Mark
  volatile external facts and say how to re-check them.
* Tables for enumerable facts (fields, errors, files, dependencies); short prose for reasoning; a diagram
  only when it says more than the words. Keep code blocks exact, comment-free and minimal.
* Delete a stale section rather than rewriting around it. A section that no longer applies is removed, not
  marked obsolete.

## Language

* In documentation content, use Chinese prose and English identifiers, matching the existing documents.
  Quote Chinese headings and labels only where they are the subject. One name for one thing everywhere;
  define a term where it first appears.
* Write for a reader with the repository, not for someone replaying your session: no 我们, 我, 如前所述,
  按约定, 上一版 (`we`, `I`, `as discussed`, `as agreed`, `our earlier version`).
* Name the thing instead of calling it 新版, 旧版, 当前, 最新 (`new`, `current`, `latest`, `old`, `legacy`).
  If compatibility requires 旧版, define it once as the version or format it means and use the same name
  throughout.
* Concrete nouns and numbers over 一些, 各种, 等 (`some`, `various`, `etc.`). If a list is partial, say what
  it covers.

## Editing an existing document

1. Read the whole document and every document that links to it.
2. Change the text in place. Remove what is no longer true; do not leave it under "history" or "notes".
3. Search the repository for the old term, path or number and fix every occurrence.
4. Re-check the links you touched and the links to any section you deleted.
5. If the subject moved to another document, move the content, update the owner, then remove it here.

## Review checklist

* No document date, document version, status badge, or review line.
* No change log, before/after narrative, or obsolete copy left in the tree.
* Every statement is true now; unknowns are explicit questions, not TODOs or empty sections.
* Each fact has one owner; links resolve; deleted sections have no inbound links.
* Search the diff outside this file for `修订|最后更新|更新记录|变更记录|版本历史|初版|修订中|待审|定稿|最新版|契约草案|未冻结|已冻结|待执行|待实现|待验收|TODO|WIP` and review each hit.
