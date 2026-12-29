# Compare two identifiers in one repository question

A server retries for 30 seconds. Its client times out after 15 seconds. To investigate whether the client can wait for all retries, preview both settings together in a trusted synthetic checkout. You only need the two names.

~~~bash
catd locate retry_window --also-focus requestTimeout --repo ./fixture
~~~

Review the paths and excerpts, including nearby context. Replace FULL_COMMIT_ID with the complete base value from the [preview](phase-62.md). Use a trusted offline model on loopback and keep the report private.

~~~bash
catd --db ./trial.sqlite ask 'The server retries for the retry window in seconds. Can a client using the request timeout in seconds wait for all retries? Cite both limits.' --repo ./fixture --focus retry_window --also-focus requestTimeout --lookup-head FULL_COMMIT_ID --model candidate --port 18153
~~~

## Evidence and limits

Supply two distinct, case-sensitive [whole identifiers](phase-61.md). The second name implies whole matching for both. The first is the positional literal for locate and the explicit --focus for ask. Inference, caller tracing and change questions are separate modes. Neither command runs project code.

One Git search at one commit shares the existing ten-second deadline and 64 KiB output limit. Overlapping context appears once. The model receives a single evidence list and one question budget. The existing Python test candidates describe the first name only.

- **matched** marks lines containing either identifier. A line with both names cannot satisfy either side on its own.
- **comparison** lists the identifiers in input order. Each **evidence** list contains one-based positions in retrieved. Eligible lines mention only that identifier of the pair. A directly following indented return can also qualify for a simple Python, JavaScript, TypeScript or TSX function header if the return mentions neither name.
- Each side must have a separate matching line before inference. Publishing an answer requires a complete observed citation from each list. A missing citation fails the run without printing an answer. Already incurred usage remains recorded.

This checks text coverage. A mention in a comment or a function header can count. Read the cited excerpts to verify the values and units. Use the structured path and line fields because generated prose can confuse evidence positions with source line numbers.

## Offline observations

Eight synthetic projects paired a Python setting with a TypeScript setting. Four new cases included 100 unrelated return statements each. Single-name controls and joint questions used the same commits, dirty working trees, questions and per-question limits of six steps, 1,024 completion tokens and 45 seconds. No manual corrections were made.

| Model | Both single-name controls combined | Joint questions | Joint answers with both return lines cited |
| --- | ---: | ---: | ---: |
| Qwen3-4B-Instruct-2507 | 32 calls, 6,117 tokens | 16 calls, 3,632 tokens | 8/8 |
| Qwen3-1.7B | 32 calls, 5,988 tokens | 16 calls, 3,351 tokens | 0/8 |

Each single-name control retrieved just one side. The smaller model's eight joint replies were withheld. The larger model correctly compared the retry and timeout values, but incorrectly suggested replay after 20 days was possible despite 14-day retention. Another reply listed both numbers without drawing a conclusion. The citation check cannot verify reasoning.

For isolated getters, [compare decimal return literals](phase-64.md) without a model.
