# Working on CatDolphin

Prefer the smallest readable change that meets a testable requirement. Keep the CLI and library behavior consistent. Add a dependency only when its benefit justifies the maintenance and build cost.

- Treat model replies, workspace files and tool output as untrusted data. Validate inputs at the boundary. Keep secrets and private content out of logs, fixtures and commits.
- Bound retries, output and concurrent work. Measure representative workloads before optimizing. Preserve cancellation and recovery behavior under load.
- Keep state transitions and their events atomic. Test retries, missing information and failure paths. Never double count cached input or turn unknown prices into zero.
- Run the checks in the README. Read the staged diff before opening a PR. Check for accidental files, changes to public behavior and missing tests. Resolve review findings and verify the final commit before merging.
