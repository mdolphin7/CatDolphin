# Phase 15C · Local question workbench

## Acceptance criteria

- Keep the existing template workbench as the default. Offer a separate question page when the operator explicitly supplies a trusted local model and port.
- Ask a free-form question about one to four selected synthetic UTF-8 text files or try a built-in two-file example. Show source names, local line numbers, excerpts, reported tokens, missing usage and elapsed time.
- The browser never supplies paths, CLI options, executables or model endpoints. Keep names in the browser. Use temporary inputs and an isolated ledger for each question. Bound request size, processing time, concurrency and total requests.
- Verify the real release CLI with an offline model, test invalid input and failed calls, and check the interface in a temporary local browser session.

## Try it

Use a trusted checkout and a trusted local chat completions server in offline mode. Follow the [model setup](../evals/comparison.md), then run from the repository root with its alias and port.

~~~bash
cargo build --release --locked
python3 -I ui/workbench/app.py --model candidate --port 18153
~~~

Open the printed loopback address. Choose **载入跨文件示例** and **提问**. Check the answer against destinations.txt, line 1. Edit the question or select your own synthetic UTF-8 text fixtures. Each submission starts a separate question. Without --model the [template workbench](phase-13.md) stays available with no inference. Stop with Ctrl+C and close the tab.

## Boundaries

Use only synthetic data on a trusted single-user machine. The workbench has no authentication. Do not forward the port. Other local programs can access the listener. The question appears in CLI arguments. The browser sends the selected texts to the workbench, which passes the question and excerpts to the configured model. A model server can log or forward inputs. File names stay in the page. The answer, names and excerpts are displayed as text. Verify that citations support the answer.

One request can run at a time, with at most 100 admitted requests per process. The question is limited to 4096 UTF-8 bytes, each file to 64 KiB and the serialized body to 512 KiB. Each CLI question gets six turns, 1024 output tokens and a 45-second model deadline. The subprocess limits are 55 seconds for ask and five for status. Closing the tab does not cancel a running question. Retrying starts a new run. Only successful answers show usage, including any missing counts. The temporary ledger and inputs are removed after processing. A forced exit may leave files behind.

## Local check

A browser trial with offline Qwen3-4B-Instruct-2507 returned Italy for both English and Chinese versions of the built-in question. Each result cited destinations.txt line 1. Two calls per question reported 314 and 317 input tokens respectively, with 24 output tokens each. Editing the question cleared the previous result. These are small synthetic examples.

With a supported sandbox, choose **试修分页错误** to [try a fixed repair](phase-16.md#try-the-sandbox-repair-in-a-browser) without submitting your question or selected files.
