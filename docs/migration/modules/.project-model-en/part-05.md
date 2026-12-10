### Reference DSL language specification

See [Reference sources and UI presentation](#引用源码与界面呈现) for the mapping between source addresses and snapshot labels.

#### Lexical structure and grammar

A reference consists of printable ASCII characters only and is case-sensitive; no case repair or Unicode folding is applied. Non-ASCII characters may appear only in percent-encoded form inside media paths. The grammar below is the sole normative grammar; both the parser and the conformance tests follow it:

```ebnf
(* 词法 *)
lower      = "a" | … | "z" ;
digit      = "0" | … | "9" ;
hex        = digit | "A" | … | "F" | "a" | … | "f" ;
unreserved = lower | "A" | … | "Z" | digit | "-" | "_" | "." | "~" ;
id         = lower { lower | digit | "_" | "-" } ;     (* 1–64 字节 *)
uint       = digit { digit } ;                         (* 超出 u64 为错误 *)

(* 语法 *)
reference  = "@{" address "}" ;
address    = "media:" media_path [ "#" selector ]
           | id [ "/" id [ "/" id ] ] [ "#" selector ] ;
media_path = ( "imports" | "outputs" ) "/" segment { "/" segment } ;
segment    = pchar { pchar } ;
pchar      = unreserved | "%" hex hex ;
selector   = "name" | "summary" | "desc" | "image" | "output" | "first" | "last"
           | "t=" time | "f=" uint | "at=" ratio ;
time       = uint ( "ms" | "s" | "." frac3 "s" | ":" digit digit [ "." frac3 ] ) ;
frac3      = digit [ digit [ digit ] ] ;
ratio      = "0" [ "." frac4 ] | "1" [ "." zero4 ] ;
frac4      = digit [ digit [ digit [ digit ] ] ] ;
zero4      = "0" [ "0" [ "0" [ "0" ] ] ] ;
```

**LL(1).** The lexer produces tokens by longest match: `media:` is a reserved token, while a lone `media` is a valid ID; selector keywords are read whole, so `f=` does not conflict with `first`. Each choice point looks only at the next token:

| Position | Next token | Branch |
|---|---|---|
| After `@{` | `media:` | Media path |
| | ID | Symbolic address |
| After an ID | `/` | Next-level member, at most two levels |
| | `#` | Selector |
| | `}` | End |
| After `#` | One of the seven fixed names, or `t=`, `f=`, `at=` | The corresponding branch; no trailing content is allowed after a selector |
| After the `uint` of a time | `ms`, `s`, `.`, `:` | The four time forms |
| After a path segment | `/`, `#`, `}` | Next segment, selector, end |

The FIRST sets of the branches are disjoint, so the grammar is unambiguous: one pass, no backtracking, each byte read once.

**Numbers.** Times are always normalized to integer milliseconds: `2.4s` is 2400, `3800ms` is 3800, and `1:02.5` is 62500. Seconds in the `m:ss` form must be less than 60; hours are not supported. More than 3 fractional digits is an error, with no rounding. Frame numbers `f=` count from 0 in display order. Ratios `at=` are normalized to integer basis points: `0.125` is 1250 and `1` is 10000; the integer part can only be a single `0` or `1`, any fraction after `1` must be all zeros, and more than 4 fractional digits is an error. Other integers allow leading zeros, which canonical printing removes. Numbers are overflow-checked as `u64`. Converting a ratio to an actual display time uses bounded integer multiplication and division rounded down; `1` takes the last frame directly.

**Media paths.** `media:imports/a.png` means `media/imports/a.png`. A path segment may directly contain only ASCII letters, digits and `-_.~`; every other byte (space, `%`, Chinese, `#`, `}`, and so on) is written as uppercase `%HH` over its UTF-8 bytes, for example a literal `}` is written `%7D` and a space is written `%20`. Each segment is decoded exactly once and validated as UTF-8; after decoding, path separators, control characters, empty segments, `.` and `..`, colons and platform reserved names are rejected. XML `src` and canvas media fields use ordinary relative paths without percent-encoding.

**Literal `@{`.** In Markdown, write `\@{`, the CommonMark backslash escape. In XML text, write `\@{` as well: a single `\` immediately before `@{` is an escape character and is removed at compile time; backslashes anywhere else are ordinary characters. That is, XML cannot place a literal backslash immediately before a reference; add a space when needed. In code spans and fenced code, `@{` is always literal text.

**No false matches.** The `@` of an email address is never followed by `{`. Markdown heading attributes start with `{#` and are stripped before scanning. Scanning happens only within the allowed intervals the parser provides, and code and HTML are already excluded. XML text is scanned as raw bytes rather than decoded text: a valid reference contains only ASCII and no `&` or `<`, so reference intervals map one-to-one to the original file; `&#64;{` decodes to `@{` but is not treated as a reference, which is the second way to write a literal `@{` in XML. A `&` inside a reference ends the current reference and reports `ref.unexpected_token`.

**Version.** The reference grammar evolves with the manifest's `schema_version`; a reference itself carries no version marker.

#### Semantic rules

The AST validates only lexical form, numeric shape and path segments. Semantics resolve in this order: the root ID (or media path), the single category the root belongs to, members level by level, the selector and target type, output and time facts, and finally the consumer's capabilities.

| Root type | Available members | Available selectors |
|---|---|---|
| Entity | `变体` or `变体/媒体`, at most two levels | Root and variant: `name`, `desc`, `image`; the root also has `summary`. A bare root and a bare `/default` resolve to the same base variant, and `desc` and `image` on the root resolve to that variant too. Media member: `name` (the media ID when unnamed); images and videos support `image`, and videos also support `first`, `last`, `t=`, `f=`, `at=`. |
| Doc | First-level section anchors | `name`; the root also has `summary`. |
| Generation node | First-level time markers | `name`, `output`; image and video nodes also have `image`, and video nodes also support frame extraction selectors. A bare reference to a time marker takes that point or interval, and `#name` takes the marker's `name`. |
| Media path | None | Images and videos support `image`; videos also support frame extraction selectors. |

`#image` takes the image of the selected primary media, or the first display frame for a video, and reports a diagnostic when it is missing. Frame numbers and times are located in display order, taking the display frame that covers that moment; the end of the duration is excluded. Out-of-bounds reports the source position. Before the actual media duration is known, the semantic layer returns a media facts requirement instead of guessing. The syntactically valid `script/s01#image` is a semantic error: the selector does not match the category.

All diagnostic codes live under the `project_model.` namespace; DSL-specific codes start with `ref.`:

| Diagnostic code | Exact interval |
|---|---|---|
| `ref.unclosed`, `ref.too_long` | From `@{` to a newline, the next `@{`, or the 1,024-byte limit. |
| `ref.invalid_id`, `ref.unexpected_token` | The invalid ID or the current token; a zero-width position when a token is missing. |
| `ref.invalid_path_escape`, `ref.invalid_path` | An invalid escape, or a path segment that is invalid after decoding. |
| `ref.unknown_selector`, `ref.invalid_argument`, `ref.numeric_overflow` | The selector name or argument. |
| `ref.root_missing`, `ref.root_ambiguous`, `ref.member_missing` | The failing root or member; ambiguity includes the candidate files. |
| `ref.selector_forbidden`, `ref.media_missing`, `ref.selector_out_of_bounds` | The selector or media address, with the referenced file and the valid range. |
| `ref.context_forbidden`, `ref.slot_unavailable` | The current use or slot target, with the role and capability reason. |

**First and last display frames.** `#first` and `#last` apply to the adopted output of a video generation node (`@{shot01#first}`, `@{shot01#last}`), the video media selected by an entity variant (`@{linxiao/default/clip#last}`) and raw video paths (`@{media:imports/a.mp4#first}`). The same address can be written directly into the `target` of `<inputs>`, omitting the outer `@{…}`. The resolved value is the same kind of frame selection request.

First and last take the first and last video frames actually presented on the playable timeline. They are located by presentation order and the timeline after container edit list mapping, covering VFR and non-zero start times. Decoder pre-roll, trimmed samples and post-end buffering do not participate; trailing black or duplicate frames participate if they are actually displayed. Locate by the actual timing table rather than deriving from the nominal frame rate or subtracting a constant from the duration. With no displayable frame, report a media diagnostic; when the request cannot be executed precisely, report a capability diagnostic.

Completion for video frame selectors lists `#first` and `#last` first, then the other frame selectors. The chip uses the source label plus 「首帧」 (first frame) or 「尾帧」 (last frame); for example `@{shot02#last}` displays 「转身 · 尾帧」; hover keeps the full address and copy keeps the original source.

#### AST, error recovery and rename

Use a small, typed, lossless AST rather than rowan or tree-sitter (Zed's language layer depends on tree-sitter, but this DSL is a single-line LL(1) grammar and does not need an incremental syntax tree): completion must know which segment the cursor is in, hover works per segment, and rename can only rewrite the bytes of an ID segment; a small AST is enough for these requirements. The AST borrows the original bytes and records the overall interval, the intervals of the root, each path segment, each member and each selector, canonical numeric values, and at most one primary syntax error.

- **Recovery.** Scanning completes a reference at `}`; on a newline, the next unescaped `@{` or the 1,024-byte limit, it ends the current reference and continues scanning from that boundary, so scanning cannot run away. The limit position is aligned to a UTF-8 boundary. When parsing fails it keeps the segments already read and the expected token, for completion at the cursor, per-segment hover and diagnostics. Any malformed input produces a diagnostic with an exact interval and never panics.
- **Printing.** Syntax-level canonical printing keeps semantic values and members; once the semantic layer has confirmed the entity identity, it prints the selector-less `@{linxiao/default}` canonically as `@{linxiao}`. With a selector or a media sub-member, `/default` is kept to avoid confusing root and variant fields. Semantic round-trip compares the parsed reference; source printing keeps the original bytes and spelling.
- **Rename.** From the AST, replace only the source interval of the root ID or member ID, and verify before writing that those bytes still hold the expected value. Because a valid reference is ASCII bytes as-is in both XML and Markdown, no escape mapping is needed.

#### Performance and offsets

Find `@` with `memchr` first, then check whether the next byte is `{`; overall O(n), no regular expressions, no backtracking. On a text change, only the corresponding field or file is rescanned, with no incremental parsing; affected projections propagate along reverse dependencies. Storage and rewriting always use UTF-8 half-open byte intervals. Line starts are precomputed per file, and converting to character or UTF-16 columns scans only the hit line. The GPUI editor converts per its own offset protocol and preserves the IME composition state. The scanner streams results as an iterator; after the per-source-file limit is reached it aggregates diagnostics and allocates no more. Budgets are in [Acceptance and testing](#验收与测试).

#### Language service and language server

For now only an in-process language service is implemented: completion, hover, diagnostics, go to definition, find references, rename and code actions, all operating on an immutable snapshot, with an interface shaped after LSP ([Z5](#参考-zed-的实现)). Diagnostics are stored grouped as in [Z4](#参考-zed-的实现). The core is pure functions, so no separate process is needed.

- Incremental computation: Salsa can track the read set of fine-grained queries automatically, at the cost of extra caching, lifetime and concurrency debugging complexity. This design uses explicit file-level and member-level invalidation indexes; re-evaluate only if the budget cannot be met and profiling shows repeated derivation.
- A future `openflow-lsp`: the project is a Git repository, and users and agents may also open it in Zed or VS Code. A thin stdio adapter can sit on the same core; it still needs an overlay for unsaved editor content, the client version, the workspace file-change stream, UTF-8 or UTF-16 negotiation at handshake (UTF-16 by default), cancellation, and workspace edits for multi-file rename. Not implemented at this stage.

#### Conformance tests

[Entity fixture](../fixtures/project-references/entity.xml) and [conformance cases](../fixtures/project-references/cases.toml) cover the base variant, bare-reference aliases, every kind of first and last frame source, input roles and display order. Valid and invalid examples live in one data file, each with a canonical AST or a stable diagnostic and byte interval. Parser tests load it; the example tables in this document and the Agent cheat sheet are also generated from it, with drift checks. `proptest` covers Unicode, escapes, prefixes, truncation, overlong input and repeated rewriting, and a `cargo-fuzz` entry covers untrusted text and escape round-trips. [Identity fixture](../fixtures/project-references/identity.toml) additionally checks ID transliteration, alias search, duplicate-name hints and the clipboard projection; [section aliases](../fixtures/project-references/script.md) and [canvas names](../fixtures/project-references/main.json) cover docs and canvas respectively.

| Input | Canonical value or diagnostic |
|---|---|---|
| `@{linxiao}` and `@{linxiao/default}` | Both resolve to the base variant; semantic canonical output uses the bare root. |
| `@{shot01#first}`, `@{shot01#last}` | The first and last display frames of a video output. |
| `@{linxiao/default/clip#last}` | The last display frame of an entity video media. |
| `@{media:imports/a.mp4#first}` | The first display frame of a raw video. |
| `<ref role="last-frame" target="media:imports/a.mp4#first" />` | Explicitly binds the first display frame to the last-frame slot. |
| `@{shot01#t=1:02.5}` | `TimeMs(62500)`, printed canonically as `@{shot01#t=62500ms}`. |
| `@{shot01#at=0.125}` | `RatioBasisPoints(1250)`. |
| `@{media:imports/A%20B%7D.png}` | Path `media/imports/A B}.png`. |
| `@{x#at=1.01}` | `ref.invalid_argument`, interval `[7,11)`. |
| `@{x#foo}` | `ref.unknown_selector`, interval `[4,7)`. |
| `@{x/young` followed by a newline | `ref.unclosed`, interval `[0,9)`, keeps the root and the members already read. |
| `@{script/s01#image}`, where `s01` is a doc section | Syntactically valid; semantically `ref.selector_forbidden`, interval `[13,18)`. |

