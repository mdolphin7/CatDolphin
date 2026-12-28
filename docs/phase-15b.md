# Phase 15B · Read-only questions across files

## Acceptance criteria

- Support two to four explicitly selected files in one ask session. Use a shared call limit, output allowance and deadline.
- Keep tool access confined to captured text. Publish the file number, local line and snapshot digest for each cited excerpt. Never join unterminated lines across file boundaries.
- Reject unseen citations, incompatible modes and aliasing with the ledger or output. Preserve the existing single-file and independent comparison behavior.
- Exercise cross-file lookups with a local model on synthetic inputs. Check exact answers, source attribution, model calls, usage and unchanged inputs.

## Try a shared question

Use a trusted offline model as described in [the ask guide](ask.md). In a disposable directory, create two synthetic files and substitute the local model alias and port.

~~~bash
printf 'route = Alpine' > routing.txt
printf 'Alpine = Italy' > destinations.txt
catd --db demo.sqlite ask 'Which country does route point to? Cite the final assignment.' --across --file routing.txt --file destinations.txt --model candidate --port 18153
~~~

The command always prints a JSON receipt. Each evidence entry includes a one-based file number in argument order, a one-based line within that file, the observed excerpt and the SHA-256 digest of that file at capture. The model uses a single sequence of global line numbers. The host maps citations back to their original files. File names are omitted from the prompt. A read can span a file boundary. Only combine files you trust to share the same context.

Each file must be nonempty UTF-8 of at most 256 KiB. Snapshots are read sequentially. They represent the captured bytes and may differ from the current files. A citation shows which excerpt was seen. It cannot establish that every source was consulted or every inference was correct. Use --verbatim for literal matching. Use --compare separately for two isolated model sessions. Memory and proposed edits are unavailable with --across.

## Offline verification

Run from the repository root with the release CLI and the same local server.

~~~bash
python3 -B evals/local.py --model candidate --port 18153 --across
~~~

The suite splits the Phase 15 synthetic inputs into two or three files without adding trailing newlines. The scorer checks the exact answer, file number, local line, excerpt, digest and unchanged inputs. The initial prompt passed 12/14. Moving the line ranges before the question yielded 14/14 with Qwen3-4B-Instruct-2507 on llama.cpp b13678, temperature zero, seed 42 and a 4096-token context. The final pass used 47 calls, 15,607 reported tokens and 16.47 seconds with no manual corrections. These are development examples on one model. Separate CLI tests exercise four files, mixed line endings, changes after capture, unseen citations and budget exhaustion.
