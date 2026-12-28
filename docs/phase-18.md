# Phase 18 · Independent repair verification

## Acceptance criteria

- Require explicit selection of a second trusted suite from the same pinned commit. Candidate discovery must never authorize execution.
- Run each suite in its own staging directory. Keep the independent file, path and diagnostics out of model messages. Compare test IDs and counts against that suite's baseline. Only a generic failure hint can reach the model.
- Refuse publication when the independent check fails, preserve usage and the checkout, and allow a corrected retry within the original budgets. Preserve the default behavior without the option.

## Try it

Follow the [repair setup](repair.md). In a disposable trusted Git repository, commit a self-contained module and two independent unittest files. Each suite must import the source without the other suite. Specify both paths explicitly.

~~~bash
catd --json repair 'Fix hour rollover' --repo ./fixture --file clock.py --test visible.py --holdout independent.py --model candidate --port 18153
~~~

The public test must reproduce an assertion failure. The holdout can already pass, for example when protecting existing behavior. The holdout path must differ from the other paths, and a byte-for-byte copy of the public test is rejected. Choose meaningful checks independently. The host cannot establish that different tests cover different behavior.

The holdout baseline runs before inference. Only patches that pass the public suite proceed to the independent sandbox. An assertion failure there permits another attempt if budget remains. Its pass or fail signal is observable to the model. An invalid baseline, runner error or changed test suite stops the repair. No additional calls, tokens or time are granted. A successful JSON receipt lists tests and holdout_tests separately. No patch is applied to the checkout.

## Offline results

Three synthetic repositories tested group rounding, hour rollover and an inclusive threshold. Each had one visible example and four unrelated definitions of the same name. The evaluation checked candidate paths against trusted fixture paths before invoking repair. Qwen3-4B-Instruct-2507 originally passed all three visible examples, but the hour patch returned the input unchanged for ordinary hours. Separate sandbox replay checked 17 inputs for grouping, 24 hours and 12 threshold inputs. Only two patches passed.

The integrated check withheld the faulty patch and published the two independently passing patches. The paired runs each used four model calls and 943 reported tokens with no manual corrections. Summed elapsed times were 2.49 seconds originally and 3.77 seconds with the additional sandbox runs. The model did not fix the hour case within two attempts. A separate scripted regression verifies recovery on a second attempt and failure with no remaining output budget. These are narrow examples with one model. The check improves rejection of bad results and does not guarantee correctness beyond the selected tests.
