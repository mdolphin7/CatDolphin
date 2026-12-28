# Phase 35 · Watch a local repair batch

## Acceptance criteria

- Start a foreground loopback viewer for one fresh session. The browser can only read fixed assets and sanitized, bounded snapshots. Browser requests cannot launch work, select a ledger, supply commands, paths or trigger repairs.
- Preserve offline import and replay. Live mode shows one root, child progress, actual usage, terminal state and failures without example data. Stop polling on completion, invalid responses, expiry or disconnection. Respect keyboard focus, narrow screens and reduced motion.
- Check a real offline batch and an interrupted batch against final ledger counts. Exercise the local page in WebKit, reject unrelated data, verify limits and stop only the processes created for testing.

## Watch one batch

Use the [release CLI](../README.md#set-up-the-cli), Python 3.9 or newer on macOS or Linux, and a trusted synthetic checkout. The watcher receives a bounded stream from standard input. It has no ledger selector, repair controls or model connection.

In one terminal, create a new private session and start the watcher from the CatDolphin checkout. Replace ./fixture with the synthetic repository root. Copy the printed ledger path for the second terminal. Open the printed loopback URL in a modern browser.

~~~bash
session=$(mktemp -d)
printf '%s\n' "$session/ledger"
catd --db "$session/ledger" --json dashboard --project ./fixture --frames 60 | python3 -EsB ui/workbench/watch.py
~~~

In a second terminal, start a [reviewed repair batch](phase-24.md) with the same session ledger while the dashboard is sampling. Supply the approved plan, repository and trusted offline model on the command line. Keep the report private.

~~~bash
catd --db /absolute/session/ledger --json repair rollover --also steps --plan-stdin --repo ./fixture --model candidate --port 18153 < reviewed.json > batch.json
~~~

The session accepts one new ledger starting at run 1, with a repair batch and up to eight sequential repair children. Never pipe a general ledger into the watcher. The page shows only started work, with generic numbered child labels. Select a node to inspect reported tokens, including the cached subset and missing usage. A moving connector marks a running child unless reduced motion is enabled. Open the final report separately in the [offline explorer](phase-34.md) for names, individual attempts and verification details.

The server reads at most 60 newline-terminated frames of 16 KiB each over five minutes. The CLI samples once per second, so this command captures about one minute. Closing the page or watcher does not cancel a repair in another terminal. If sampling ends early, an active frame has no final result. The browser stops following after a final frame, invalid input, interrupted stream, stale live feed, network error or 600 polls. Reload while the host is still running to reconnect. The foreground host exits three minutes after reading ends or on Ctrl+C. The operator owns the session directory and ledger.

Only fixed local assets and a sanitized snapshot are served. The watcher binds IPv4 loopback on an ephemeral port. A session header separates page instances. Other local processes could still read the page, so keep this synthetic and local. No source, patches, task names, arbitrary labels, file paths or review data are needed. The watcher checks format and consistency but cannot verify the provenance of the supplied stream.

## Offline checks

A temporary producer sampled a four-task Qwen3-4B-Instruct-2507 repair every 250 ms. WebKit showed one active root with one active child, then five completed nodes and 2,494 reported tokens in 5.83 seconds. In a separate interrupted run the parent ended cancelled with 261 reported tokens and one unknown call. Both totals matched the final ledger. No manual corrections were made. The browser made no model calls. Replaying the captured stream at 1,230 and 320 CSS pixels preserved focus and selection. Invalid and unfinished streams stopped with an explicit warning at 375 pixels.
