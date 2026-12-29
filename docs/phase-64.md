# Compare two decimal return literals offline

A service keeps events for 14 days and a client waits 20 days before replay. To check the numbers without a model, run this in a trusted synthetic checkout with one simple getter per file.

~~~bash
catd locate retention_days --also-focus replayDelay --compare-integers --repo ./fixture
~~~

The Python file in this example contains only the following lines.

~~~python
def retention_days():
    return 14
~~~

The TypeScript file contains only these lines.

~~~typescript
export async function replayDelay() {
  return 20;
}
~~~

The [paired preview](phase-63.md) gains an **integer_comparison** object. Its **operands** follow the order of the two terminal arguments. Each operand includes the identifier, value and a one-based **evidence** index into the retrieved rows. Check the file, source line and excerpt there. The **order** compares the first value with the second. Here it is **lt** because 14 is less than 20. Reversing the names gives **gt**. Equal values give **eq**.

## Scope and limits

- The command checks literal text only. It cannot determine units, runtime values or whether replay will succeed. It runs no repository code, opens no ledger and makes no model calls. The flag is available only on locate with --also-focus.
- Both identifiers must be unique whole-name hits in the eligible text search. Reserved or forbidden binding names are rejected. Each name must identify a separate file starting with the exact zero-argument header form above. JavaScript, TypeScript and TSX also accept the export function form without async. The indented return must be the next line, with one space before the number. Python omits the semicolon. JavaScript and TypeScript require the semicolon and a closing brace on its own line.
- Use canonical nonnegative decimal digits from 0 through 9007199254740991. Leading zeros, expressions, wrappers, comments, extra lines and other content are rejected. LF and CRLF are supported.
- Complete committed files are checked at the preview commit, with at most 1,024 bytes per file within the shared 64 KiB Git output and ten-second lookup limits. Use [--lookup-head](phase-62.md) to require the reviewed commit. Keep previews private.

## Offline checks

Eight earlier synthetic pairs gave the expected order in both directions. The check also rejected eight unsupported numeric or duplicate definitions and five uncertain contexts including strings, decorators and rebindings.

On four additional projects the literal check returned all four expected orders without manual correction or inference. Separate paired questions on the same commits used eight calls and 1,829 tokens with Qwen3-4B-Instruct-2507. It got three orders right but described 2,048 as less than 1,024. Qwen3-1.7B used eight calls and 1,812 tokens. The citation guard withheld all four replies. The literal comparisons took 0.27 and 0.25 seconds in the two runs. The corresponding model questions took 3.24 and 1.59 seconds. These measurements cover only the small fixtures above.

For files containing several assignments, use [constant comparison](phase-65.md).
