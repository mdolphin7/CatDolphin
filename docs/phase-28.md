# Phase 28 · Repair a module that imports project code

## Acceptance criteria

- Allow explicitly reviewed shared Python modules in both test sandboxes while keeping independent dependencies private. Keep the four-module total limit per task, pinned regular blobs, replay checks and loaded-file requirements.
- Reject conflicts across the plan, missing imports and unused dependencies. Never copy the checkout, authorize paths from model output or grant additional edits.
- Verify the same single-function repair with a shared policy and two private downstream modules. Compare fixed-budget offline runs with equivalent self-contained source, including success, retries, tokens, elapsed time and manual corrections.

## Review and run

Use the [external task plan](phase-20.md) with the [independent suite](phase-27.md). For example, hour.py imports HOURS from policy.py. The visible test imports next_hour directly. The independent test calls it through rates.py and cart.py. Add these fields to the task after reviewing the files at its pinned commit.

~~~json
{
  "shared_modules": ["policy.py"],
  "holdout_modules": ["rates.py", "cart.py"]
}
~~~

Each shared module must be loaded by both suites. Each independent module is staged only for the independent checks. No module can have both roles anywhere in the plan. Their combined count cannot exceed four per task. Each file has the existing 16 KiB limit. Omit either list for an empty set. The model sees the original imports and visible failure diagnostics, so use only non-sensitive shared modules. The host does not append dependency files to the prompt. Only the approved source function can change.

When a source has a single return-like line, the example JSON in the prompt uses its actual number. With zero or multiple matches it retains the original example. This is a text heuristic. The model must still specify an edit and pass all existing source, AST and test checks.

## Offline trial

With the original line 2 example, Qwen3-4B-Instruct-2507 produced invalid edits on all four tasks with a preceding import or constant. Using the actual return line, it verified 3/4 with inline constants (2,254 tokens, 5.04 seconds) and 3/4 with shared modules (2,259 tokens, 5.12 seconds). Both used four retries.

Four held-out cases changed the policy values and moved returns to lines 4 through 7. With shared module staging in both runs, the original prompt verified 0/4 in 12 retries, 5,103 tokens and 7.01 seconds. The updated example verified 4/4 in two retries, 1,627 tokens and 4.56 seconds. Each task had four attempts, 1,024 completion tokens and 45 seconds. All checks used two private downstream wrappers with no manual corrections. These are small synthetic comparisons with one model.
