# Compare settings in constant modules

Use a trusted synthetic checkout to compare two nonnegative integer settings in the same file or across files. Supply their names in the order you want to compare. No file selection, model, ledger or code execution is needed.

~~~bash
catd locate KEEP_DAYS --also-focus replayDays --compare-integers=constants --repo ./fixture
~~~

For example, service.py could contain the following assignments.

~~~python
KEEP_DAYS = 14
POOL_SIZE = 16
~~~

And client.ts could contain these exports.

~~~typescript
export const replayDays = 20;
export const workerCount = 16;
~~~

The result includes the [paired preview](phase-63.md) and an **integer_comparison**. The example gives **lt** because 14 is less than 20. Comparing POOL_SIZE with workerCount gives **eq**. Comparing POOL_SIZE with KEEP_DAYS gives **gt**. Each operand's **evidence** is a one-based position in retrieved, where you can check the file, source line and assignment. Check units and meaning separately.

## Supported files

- Every nonempty line must follow the exact spacing shown above. Python names start with an uppercase ASCII letter and use uppercase letters, digits and underscores. JavaScript, TypeScript and TSX require export const and a trailing semicolon. Names use ASCII letters, digits and underscores, with no initial digit. Reserved binding names are rejected.
- Each value uses decimal digits from 0 through 9007199254740991. Leading zeros, signs, expressions, strings, comments and duplicate names within a file are rejected. LF and CRLF are supported. Each selected name needs one whole-name hit across the eligible search.
- Validation covers the complete committed files, including lines beyond the preview. A shared file is read once. The limit is 1,024 bytes per file within the existing 64 KiB Git output budget and ten-second deadline. The preview may include nearby settings. Keep it private.
- Use [--lookup-head](phase-62.md) for a reviewed commit. Bare [--compare-integers](phase-64.md) still requires isolated getters. The two formats cannot be mixed in one comparison.

## Offline results

Eight synthetic projects included four independent cases with zero, equal values, adjacent large integers and different file layouts. The constant check returned all eight expected orders with no manual corrections. Separate paired questions on the same snapshots gave the following results.

| Method | Calls | Tokens | Seconds | Clear correct orders |
| --- | ---: | ---: | ---: | ---: |
| Constant comparison, first run | 0 | 0 | 0.45 | 8/8 |
| Qwen3-4B-Instruct-2507 | 16 | 3,941 | 7.08 | 7/8 |
| Qwen3-1.7B | 16 | 3,732 | 2.68 | 0/8 |

The larger model called two values of 16 both unequal and equal in one answer. The smaller model listed two values without giving their order once. The citation guard withheld its other seven replies. These measurements apply only to the supported fixtures and do not predict general model accuracy.
