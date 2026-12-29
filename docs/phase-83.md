# Check one local subtraction repair without a model

Use a trusted disposable synthetic repository, the [repair sandbox](repair.md)
and a [reviewed plan](phase-20.md) outside the checkout. Review all code and
suites at the pinned commit. The plan grants permission to run those suites.
Select one task and the fixed rule explicitly in the terminal.

~~~bash
catd --json repair parcel_fee --plan-stdin --local-rule subtract-floor-zero \
  --repo /absolute/path/to/fixture --timeout-secs 45 < reviewed.json
~~~

The task goal must be exactly `Subtract DISCOUNT from x with a minimum result of 0. Input x is a plain integer.`
for the example below. The operator must confirm the input type before choosing this rule. The single shared module `policy/parcel_fee.py` must contain
only `DISCOUNT = 11` followed by a newline. Use a positive decimal integer without
leading zeros and an uppercase identifier starting with a letter. The entire
source must match this three-line form with a final newline. The import, symbol
and identifier must agree with the selected task and shared setting. The
import may omit the source root (src) and the package initializer suffix.
The local rule checks the pinned tree's file names for competing source,
bytecode and native modules for both the implementation and setting without loading them. It declines if the listing
exceeds 16 KiB or contains a conflict.

~~~python
from policy.parcel_fee import DISCOUNT
def parcel_fee(x):
    return x - DISCOUNT
~~~

The candidate returns the difference when x exceeds the allowance, otherwise
zero. The CLI checks the original failure, replays the patch in isolation,
validates the return expression and runs the visible and independent suites.
Local suites must be single-threaded. Each must call the approved function
during execution on both versions. Calls during discovery and execution
require plain integer inputs and the pinned setting. A temporary override
during a call fails validation.
A mismatch, failed check, timeout or changed HEAD during verification withholds
the patch. An interruption during output can leave bytes on stdout. Discard
all output on a nonzero exit, even after the local checks passed message. No edit is written to the checkout.

A successful JSON receipt includes `local_rule` and one local attempt. The
ledger records a `local_repair` run without model usage events. No model,
port, multiple tasks, retry budget or fallback is allowed. This command does
not learn or enable a rule from previous repairs. Ordinary model repairs and
batch reports remain unchanged.

## Synthetic comparison

Two groups of four matching tasks ran on the same pinned inputs as the model
controls. Both groups passed all checks with no manual edits. The local route
used one process per task and the controls used reviewed batches with four
attempts per task. Timings exclude model startup. Local timings include an
additional patch application check without applying changes.

| Route | Verified | Model calls | Reported model tokens | Seconds |
| --- | --- | --- | --- | --- |
| Qwen3 4B Instruct 2507 | 8/8 | 16 | 4,370 | 11.51 |
| Local, same inputs | 8/8 | 0 | 0 | 5.12 |
| Qwen3 1.7B | 8/8 | 16 | 4,442 | 9.18 |
| Local, same inputs | 8/8 | 0 | 0 | 5.78 |

These are hand-selected matching tasks. Qualification and automatic routing
are outside this comparison. A conflicting private requirement rejected the
candidate even when the public example passed.
