# CatDolphin review guide

Prioritize observable correctness, safety and reliability. Give the failing input, impact and a small regression test for each actionable finding.

- Check that state changes commit with their events and repeated usage observations cannot inflate totals. Missing observations, unknown prices and zero are distinct.
- Trace whether untrusted text can expand permissions or expose private input. Check bounds on tool output, retries and resource consumption.
- Look for blocking operations on async workers, locks held across awaits, and unnecessary copies of large histories. Explain the affected workload.
- Favor simple, testable Rust with explicit errors. Flag behavior changes without tests, especially across operating systems. Avoid speculative refactors and style changes covered by rustfmt.
