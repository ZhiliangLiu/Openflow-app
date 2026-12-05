# AGENTS.md — Writing documents under `docs/`

Rules for every document under `docs/`. The repository root `AGENTS.md` applies as well. A nested
`AGENTS.md` adds rules for its own directory; it must not contradict this file.

A document is the current truth about its subject. It has no edition, no past and no visible lifecycle.
A reader who joins today should learn what is true now, not what happened while the document was written.

## Forbidden metadata

None of the following appears in a document, in any form:

* A date, version, edition, readiness or review state of the document itself, or a status label that
  describes the document rather than its subject.
* A change log, revision history, or a before/after comparison of two designs.
* A placeholder, commented-out text, or an empty section kept as a promise.

Git is the history. If a reader needs to know how something changed, `git log` answers it; the document
answers what is true.

Dates are allowed only when the date itself is a fact the reader needs: the observation date of a volatile
external fact, or a date that is part of a data format. Put it next to that fact. Never use a date to tell
the reader how fresh the document is.

## What may look like history

Some subjects are historical, and the document must describe them:

* **Old data formats and compatibility.** Write the current rule. Do not narrate the sequence of migrations
  or when each one landed.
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
* When a document is replaced, delete it and update every link in the same change. Never keep a copy of a
  replaced document.
* Prefer a relative link to another document under `docs/`. Link to the code, test or external source that
  proves a claim instead of pasting it.

## Structure

* The title names the subject, not the action or the date.
* The opening paragraph says what the reader can do with the document and what it covers. Do not explain
  why the document exists or how it was produced.
* Make clear what the document specifies: current behavior, a required target, a reference or a process
  rule. Do not describe a plan in the present tense or current behavior in the future tense.
* State requirements once, in the section that owns them, and word them so a reader can tell a
  requirement, current behavior and an allowed choice apart. An undecided point goes to an explicit
  open-questions section with the options and the owner.
* Every claim a reader may doubt needs a checkable source: path and symbol, command, test or link. Mark
  volatile external facts and say how to re-check them.
* Tables for enumerable facts; short prose for reasoning; a diagram only when it says more than the words.
  Keep code blocks exact, comment-free and minimal.
* Delete a stale section rather than rewriting around it. A section that no longer applies is removed, not
  marked obsolete.

## Language

* In documentation content, use Chinese prose and English identifiers, matching the existing documents.
  Quote headings and labels only where they are the subject. One name for one thing everywhere; define a
  term where it first appears.
* Write for a reader who has the repository but not the discussion behind the document: no first person and
  no references to what was said or agreed earlier.
* Name things by what they are, not by their age or novelty. If compatibility requires referring to an old
  version or format, define it once and use the same name throughout.
* Prefer concrete nouns and numbers. If a list is partial, say what it covers.

## Editing an existing document

1. Read the whole document and every document that links to it.
2. Change the text in place. Remove what is no longer true; do not park it elsewhere in the document.
3. Search the repository for the old term, path or number and fix every occurrence.
4. Re-check the links you touched and the links to any section you deleted.
5. If the subject moved to another document, move the content, update the owner, then remove it here.

## Review checklist

* No document date, version, status or review line.
* No change log, before/after narrative, or obsolete copy left in the tree.
* Every statement is true now; unknowns are explicit questions, not placeholders or empty sections.
* Each fact has one owner; links resolve; deleted sections have no inbound links.
* Search the diff outside this file for leftover metadata, status and history phrasing, and review each hit.
