# Phase 17B · Link a Python definition to its tests

## Acceptance criteria

- For an exact Python function name, return checkable candidate locations for its definition and a related test in the pinned Git snapshot. Require a matching direct import and a call in the same test file. Keep candidates separate from model citations.
- Exercise multiple faults and misleading same-name definitions. Preserve ambiguity. Do not execute code, edit files, or grant a candidate authority to run tests.
- Verify previously unused synthetic repositories with the same offline model, checking locations against Git, response quality, reported tokens, human interventions and elapsed time.

## Try it

Use the [release CLI](../README.md#set-up-the-cli) and a trusted synthetic checkout. Supply the literal from a traceback or a question. The command searches committed sources without opening a ledger or contacting a model.

~~~bash
catd locate page_count --repo ./fixture
~~~

The JSON receipt gives the commit, retrieved excerpts and up to 32 candidate links. Check candidates_truncated before inspecting the list. Each candidate gives the file and definition_line plus the test path, import_line and assertion_line. Match those locations to the retrieved rows at the same commit. All cited flags are false for locate. [Repository questions](phase-17.md) return the same candidate fields alongside separate model citations.

This is a text heuristic for simple ASCII Python names. It recognizes a top-level def and a direct from-module import in test_*.py or *_test.py followed by the first matching assert or self.assertEqual call. For example, both `self.assertEqual(page_count(26), 2)` and `self.assertEqual(2, page_count(26))` count. The expected-first form requires a decimal integer with an optional sign and no leading zeros. A second matching test makes the pair ambiguous for reviewed repairs. It checks modules and package initializers in both root and src layouts and leaves multiple matches visible. Aliases, multiline syntax, relative imports, dynamic dispatch and local rebinding may be missed or misinterpreted. Text inside strings can resemble code. An empty list does not establish absence of tests. Candidate paths are review hints only. No test is run, selected for repair or authorized for execution.

Direct test lookup also recognizes single-line predicate checks such as
self.assertTrue(has_room(5)) and self.assertFalse(is_full(12)). The function
call must start the first argument. These are lexical candidates. Multiple
matching test files still block a reviewed repair. Downstream caller links
and their citation requirements are unchanged.

A direct test may import multiple distinct ASCII names on one line, as in
`from fees import UNIT, charge`. Aliases, wildcards and parenthesized lists
are outside this lookup. Grouped imports allow spaces and tabs after
`from`, around `import` and around commas. Module components and imported names
exclude Python keywords, including those reserved in Python 3.9.
A module path can contain `__debug__`, but a
binding cannot use that name. The 256-byte focus limit applies to the target
symbol. Sibling names must fit the existing 480-byte path and excerpt budget.
Grouped imports count toward ambiguity for reviewed model repairs. Downstream
caller links and the local subtraction rule ignore them when selecting a test.

## Offline checks

Each of six fresh synthetic repositories contained 100 unrelated modules, four misleading definitions of the same name, one implementation, one caller and one test. Development cases covered retry delays, comparison with zero and remaining time. Separate cases used nested modules and unittest assertions for partial groups, hour rollover and a threshold boundary. All six returned exactly the expected implementation, import and assertion locations. Unit tests also exercise duplicate definitions, unrelated assertions, ordering and truncation.

A single paired offline Qwen3-4B-Instruct-2507 run against cf3477c kept the same retrieval order and prompt. Both versions cited the faulty return and the assertion together in four of six answers, with 19 calls, 8,124 reported tokens and no manual corrections per version. Elapsed times were 13.06 and 13.68 seconds respectively. The earlier version had no candidate field. The candidate list provides independently checkable locations even when the answer omits a citation. This trial did not evaluate patch correctness.
