# Find tasks that kept proposing unchanged edits

Open the [Run explorer](../ui/index.html) and import one synthetic repair
batch JSON. Under **Repair outcomes**, look for tasks with consecutive
unchanged edits. This means at least two successive attempts proposed
existing return lines without changing them. The lines can differ. Each
task counts once, even with a longer sequence. **Later verified** counts
individual tasks that subsequently passed their checks.

The separate call and token totals cover only tasks where every attempt
was unchanged and there were at least two attempts. A mixed sequence can
contribute to the task count but never to these usage totals. Batch exports
contain whole-task usage, so the viewer cannot price a particular attempt.
Cached input counts once. A repeated proposal of a previously failed patch
is a separate outcome.

## Offline checks

Across six synthetic workflows on Qwen3 1.7B, four tasks returned unchanged
lines on all four attempts. They accounted for 16 calls and 4,930 of 9,970
reported tokens. None recovered. Qwen3 4B Instruct 2507 had no consecutive
unchanged edits on these fixtures. Each report was inspected separately.
The totals above combine the observations manually.

Varying sampling after two identical unchanged replies produced no additional
verified repairs. Constraining the response format also failed to recover a
task and added 32 tokens. No retry, prompt or model settings changed in the
product. A fourth-attempt success in a scripted control shows why the viewer
cannot infer that a future retry would fail.
