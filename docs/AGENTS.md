# AGENTS.md — Writing documentation under `docs/`

Applies to every document under `docs/`. The repository root `AGENTS.md` applies as well. A nested `AGENTS.md` adds rules for its own directory but must not contradict this file.

A document describes what is currently true about its subject. It has no edition, no past and no visible lifecycle. A reader who starts today should learn what is true now, not what happened while the document was being written.

## Forbidden metadata

The following must not appear in a document in any form:

* The document's own date, version, edition, readiness or review status, or a status label that describes the document itself rather than its subject.
* A changelog, revision history, or a before-and-after comparison of two designs.
* Placeholders, commented-out text, or empty sections kept as promises. Scoped exception: `docs/user-guide/` is governed by [`user-guide/AGENTS.md`](user-guide/AGENTS.md), which defines the allowed screenshot placeholder format until screenshots are captured.

Git is the history. If a reader needs to know how something changed, `git log` answers; the document answers what is true now.

A date is allowed only when the date itself is a fact the reader needs: the observation date of a volatile external fact, or a date that is part of a data format. Put it next to that fact. Never use a date to tell the reader how new the document is.

## Content that looks like history

Some subjects are themselves historical, and the document must describe them:

* **Old data formats and compatibility.** Write the current rules. Do not narrate the migration order or when each migration landed.
* **Behavior retained from `master`.** Migration documents must state the old application's behavior and data formats, because new code is checked against that contract. This is subject content, not document history. Reference to `master` is allowed when it states a compatibility requirement; do not narrate how the design evolved.
* **Released API versions.** Version identifiers on types, file formats or protocols are content. The document's own version number is forbidden.
* **Deprecation.** State what callers must do now and what the old form must still support. Do not state when something was deprecated or who decided it.

## Single source of truth

* One subject is owned by exactly one document. Other documents link to it instead of copying it. Repeat a rule only when a reader might see just one file and must be able to act on it.
* Do not keep two copies of the same content, two documents describing the same interface, or a summary elsewhere that can drift.
* When a document is replaced, delete it in the same change and update every link. Never keep a copy of the replaced document.
* Prefer a relative link to another document under `docs/`. Link to the code, test or external source that proves a claim instead of pasting it.

## Structure

* Headings name subjects, not actions or dates.
* The opening paragraph states what the reader can do with the document and what the document covers. Do not explain why the document exists or how it came about.
* State what the document prescribes: current behavior, a required goal, a reference, or a process rule. Do not describe plans in the present tense or current behavior in the future tense.
* State a requirement once, in the section that owns it, and phrase it so the reader can distinguish requirements, current behavior and permitted choices. Put open points in an explicit open questions section with options and an owner.
* Every claim a reader might doubt needs a verifiable source: a path and symbol, a command, a test or a link. Mark volatile external facts and say how to recheck them.
* Use tables for enumerable facts, short paragraphs for reasoning, and diagrams only when a diagram conveys more than text. Keep code blocks precise, comment-free and minimal.
* Delete an outdated section instead of rewriting around it. Remove a section that no longer applies rather than marking it outdated.

## Language

* Document content uses English prose and English identifiers, consistent with the existing documents. Scoped exception: `docs/user-guide/` is a bilingual user-facing documentation tree (`en/` and `zh-CN/`) governed by [`user-guide/AGENTS.md`](user-guide/AGENTS.md). Quote headings and labels only when they are themselves the subject. Use the same name for the same thing everywhere; define a term at first use.
* Write for a reader who owns the repository but did not take part in the discussions behind the document: no first person, no references to what was said or agreed earlier.
* Name things after what they are, not after new or old. If compatibility requires referring to an old version or format, define it once and use the same name throughout.
* Prefer concrete nouns and numbers. When a list is incomplete, state what it covers.

## Editing existing documents

1. Read the whole document, and every document that links to it.
2. Change the text in place. Delete content that is no longer true; do not park it elsewhere in the document.
3. Search the repository for old terms, paths or numbers and fix every occurrence.
4. Recheck the links you changed, and links to deleted sections.
5. If a subject has moved to another document, move the content, update the owner, then delete it here.

## Review checklist

* No document date, version, status or review line.
* No changelog, before-and-after narrative, or outdated copy left in the repository.
* Every statement is true now; unknown items are explicit questions, not placeholders or empty sections.
* Every fact has exactly one owner; links resolve; deleted sections have no inbound links.
* Search the diff outside this file for leftover metadata, status and historical phrasing, and review each occurrence.
