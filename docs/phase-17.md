# Phase 17 · Repository lookup

## Acceptance criteria

- Start with a question and a trusted synthetic Git repository. Find relevant code, callers and tests without selecting individual files.
- Pin the commit before retrieval. Ignore working-tree changes, untracked files, symlinks and hidden directories. Do not execute repository code or let the model select paths or Git options.
- Distinguish retrieved context from model citations. Map every accepted citation to a real file and line in that commit, rejecting unseen evidence.
- Bound search time and output. Keep the existing model budgets and measure calls, latency, reported tokens and answer quality independently.

## Try a repository question

Use a disposable, trusted Git checkout with synthetic data, a trusted offline chat server and a ledger outside the checkout. Run the [release CLI](../README.md#set-up-the-cli) with a symbol from a committed source file. Replace the example paths, model alias and port as needed.

~~~bash
catd --db ./trial.sqlite ask 'Why does page_count miss a partial page?' --repo ./fixture --model candidate --port 18153
catd --db ./trial.sqlite ask 'When is this raised?' --repo ./fixture --focus 'invalid billing page size' --model candidate --port 18153
~~~

The search uses the first backtick-delimited phrase or an ASCII identifier containing an underscore, including private names such as _page_count. Use --focus for a single underscore, Unicode names or other ambiguous symbols. The explicit literal can contain up to 256 bytes. The host searches one pinned HEAD across Python, Rust, Go, JavaScript, TypeScript, TSX, Java, C#, CPP and header files. Git returns fixed-string matches and three nearby lines on each side. Hidden paths and blank lines are omitted. Matching is case sensitive. A search may miss indirect references or unrelated names. Only use repositories whose tracked source paths and contents may be shared with the model. Do not redirect output into the checkout.

The JSON result includes the commit ID and retrieved rows. Each row has a repository path, a one-based source line, its excerpt and two independent flags. The matched flag indicates a literal hit. The cited flag indicates an excerpt the model saw and cited. Neither establishes that a claim is correct. Use these structured locations when checking the answer. Numbers in generated prose may refer to the temporary evidence list.

Repository retrieval has a separate ten-second timeout and a 64 KiB Git output cap including framing. The command rejects non-UTF-8 results and visible rows whose path and content exceed 480 bytes. Narrow the search if it fails. The normal ask budgets apply to inference. No working-tree edits, repository tests, memory, comparison, verbatim mode or patch proposals are enabled by this option.

## Offline trial

On a 126-file synthetic repository, Qwen3-4B-Instruct-2507 identified floor division as the cause of dropped partial pages in both English and Chinese. It also located the caller using a page size of 25 and explained the nonpositive size check from an error literal. All returned locations and excerpts matched the pinned commit, despite a dirty source and an untracked decoy. The Chinese answer cited the definition and test but omitted the actual division line. The four questions used 11 calls, 3,914 reported tokens and 7.96 seconds without human correction. This trial exercised one small defect with 120 unrelated modules. It did not apply a fix or run tests in that repository.

To follow Python wrappers to downstream tests, see [caller evidence](phase-26.md). To find candidate Python implementation and test pairs without a model, see [local candidate lookup](phase-17b.md).

To ask using adjacent English words without supplying the exact Python name, try [--infer-focus](phase-59.md).

To exclude longer names that contain the search term, try [whole identifier search](phase-61.md).

[Preview the evidence and pin the reviewed commit](phase-62.md) before asking a model.
