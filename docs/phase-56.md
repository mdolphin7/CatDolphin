# Phase 56 · Inspect caller evidence offline

Open [Caller explorer](../ui/callers.html) directly, or choose **Trace callers** from the offline [Run explorer](../ui/index.html). Choose **Open trace** and select one synthetic JSON file exported by [caller lookup](phase-26.md). No server or model is needed to inspect a file.

To generate an export from a trusted synthetic checkout, use the release CLI and keep the report private outside the project.

~~~bash
catd locate box_count --repo ./fixture --callers > trace.json
~~~

An answer exported by catd ask with --repo and --callers also works. Only use a trusted offline model for that command. Reports may contain source code and paths.

## Read the links

Each arrow points from a definition to a caller or test. The cards list reported links once without recursively expanding a branch or cycle. Multiple possible definitions and cycles have warnings. A truncation warning means additional links may be missing. Even a complete export represents a bounded text search.

- **Caller** connects a definition to a wrapper. Check the import, local alias if present and return line.
- **Direct test** refers to the original symbol. **Downstream test** refers to a reached wrapper.
- Choose a numbered reference to focus the corresponding excerpt. Press Escape there to return. The number after # is its position in the export. L indicates the line in the reported source file.
- **Match** marks a search hit. **Cited** marks a row the answer reported citing. Other retrieved rows are context. The answer may mention lines it did not cite. The export supplies no token totals.

The page checks references against the supplied rows. It cannot authenticate the commit, verify a conclusion, run tests or authorize edits. Opening another file or choosing **Clear** removes the previous view. The files remain on disk.

## Limits and checks

Use UTF-8 JSON up to 512 KiB, with at most 2,048 excerpts and 32 links in each category. The viewer accepts simple relative ASCII paths up to 240 characters. It rejects missing references, duplicate locations, conflicting import bindings, unsupported control characters and inconsistent citations. Conservative [alias checks](phase-55.md) can reject ambiguous evidence.

WebKit opened 23 synthetic reports at 1,230, 375 and 320 CSS pixels. These included eight real offline answers, their lookups and seven cases covering branches, ambiguity, cycles, truncation, empty results, mixed test links and repeated definitions in one file. All 420 reference buttons per width focused their reported excerpt and returned focus on Escape. Malformed replacement, literal HTML-like text and clearing were also checked. The temporary loopback host received only static asset requests. Inspection added no inference calls.

For questions that need both the calculation and the downstream test, [require citations to both lines](phase-57.md).
