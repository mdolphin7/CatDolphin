# Search for a whole identifier

When a question about active_seats picks up inactive_seats or active_seats_old, add --whole-identifier to a read-only [repository question](phase-17.md). Use a trusted synthetic checkout and a trusted offline loopback model.

~~~bash
catd --db ./trial.sqlite ask 'How are active seats counted?' --repo ./fixture --focus active_seats --whole-identifier --model candidate --port 18153
~~~

The option also works with [Python](phase-59.md) and [JavaScript or TypeScript](phase-60.md) phrase inference. Inference runs first. Supply --focus explicitly if discovery cannot select a unique name. Caller tracing and change questions exclude this option. Default searches still use substrings. Change questions require both --changes-since and --expect-head. A lone revision flag fails before inference.

## Boundaries

The focus must start with an ASCII letter or underscore and contain only ASCII letters, digits and underscores, up to 256 bytes. Matching is case sensitive. A match must have a line edge, ASCII whitespace or ASCII punctuation other than dollar and underscore on each side. This conservative rule excludes adjacent non-ASCII characters, even punctuation. Comments and quoted strings can match.

The matched flag identifies lines containing at least one whole match. Three lines of surrounding context on each side can still include similar names. Check cited separately to see which excerpts the model referenced. Retrieval uses the same pinned commit, time limit and Git output budget as ordinary lookup. It never runs repository code.

## Offline comparison

Twelve synthetic Python, JavaScript and TypeScript projects included misleading prefixes, suffixes, dollar signs and non-ASCII neighbors. Each pair used one commit and the same explicit focus, question, model and budget of six steps, 1,024 output tokens and 45 seconds. No manual corrections were made.

| Model | Search | Calculation cited | Calls | Reported tokens | Seconds |
| --- | --- | ---: | ---: | ---: | ---: |
| Qwen3-4B-Instruct-2507 | Substring | 9/12 | 32 | 10,789 | 14.59 |
| Qwen3-4B-Instruct-2507 | Whole | 12/12 | 24 | 4,159 | 6.06 |
| Qwen3-1.7B | Substring | 0/12 | 24 | 6,280 | 5.56 |
| Qwen3-1.7B | Whole | 10/12 | 24 | 4,200 | 2.91 |

The larger model corrected a claim that monthlyRent returned a constant. The smaller model sometimes returned a number alone even when it cited the calculation. Citation counts measure evidence coverage. These examples deliberately stress substring collisions and cannot predict general savings.

In separate inference runs, both models reproduced the explicit whole-match answers and usage on ten projects. Two JavaScript or TypeScript questions with non-ASCII name collisions stopped at discovery before any model call.
