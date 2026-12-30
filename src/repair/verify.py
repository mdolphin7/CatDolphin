"""Fixed unittest entry point. Run only inside the platform sandbox."""
import ast
import hashlib
import io
import json
import os
import resource
import sys
import tokenize
import unittest
from pathlib import Path

resource.setrlimit(resource.RLIMIT_CPU, (5, 5))
if sys.platform.startswith("linux"):
    # RLIMIT_NPROC is per real UID. Fail closed if this process is exempt.
    resource.setrlimit(resource.RLIMIT_NPROC, (0, 0))
    try:
        child = os.fork()
    except BlockingIOError:
        pass
    else:
        if child == 0:
            os._exit(0)
        os.waitpid(child, 0)
        sys.exit(2)
    resource.setrlimit(resource.RLIMIT_AS, (256 << 20, 256 << 20))
symbol = sys.argv.pop() if len(sys.argv) == 4 else None
source, test = sys.argv[1:]


def return_expression(tree, line):
    for node in ast.walk(tree):
        if isinstance(node, ast.Return) and node.lineno == node.end_lineno == line:
            return node
    raise ValueError('expected one return expression')


def validate(baseline, line):
    # Only one expression can change. Compare the rest of the AST as well
    # so that a semicolon or a continuation cannot introduce another statement.
    original = ast.parse(baseline)
    candidate = ast.parse(Path(source).read_bytes())
    before = return_expression(original, line)
    after = return_expression(candidate, line)
    allowed = (ast.Name, ast.Load, ast.Constant, ast.UnaryOp, ast.USub, ast.UAdd,
               ast.Not, ast.BinOp, ast.Add, ast.Sub, ast.Mult, ast.Div, ast.FloorDiv,
               ast.Mod, ast.Compare, ast.Eq, ast.NotEq, ast.Lt, ast.LtE, ast.Gt, ast.GtE,
               ast.BoolOp, ast.And, ast.Or, ast.IfExp)
    if after.value is None:
        raise ValueError('unsupported expression')
    for node in ast.walk(after.value):
        if isinstance(node, ast.Call):
            reject(1, 'Function calls are forbidden. Rewrite the logic with arithmetic or a conditional expression.')
        if not isinstance(node, allowed):
            raise ValueError('unsupported expression')
        if isinstance(node, ast.Constant) and type(node.value) not in (bool, int, float):
            raise ValueError('expected numeric or boolean constant')
    if ast.dump(before) == ast.dump(after):
        raise ValueError('unchanged expression')
    after.value = before.value
    if ast.dump(original) != ast.dump(candidate):
        raise ValueError('unexpected code change')


def reject(fd, reason):
    report = dict(rejected=True, failure=reason, tests=0, failures=0, passed=False, suite='')
    os.write(fd, json.dumps(report).encode())
    sys.exit(0)


def return_lines(target, source_bytes):
    # AST columns count UTF-8 bytes after decoding the source.
    encoding, _ = tokenize.detect_encoding(io.BytesIO(source_bytes).readline)
    if encoding not in ('utf-8', 'utf-8-sig'):
        return set()
    lines = source_bytes.split(b'\n')
    pending = list(target.body)
    found = set()
    while pending:
        node = pending.pop()
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            continue
        if isinstance(node, (ast.Yield, ast.YieldFrom)):
            return set()
        if isinstance(node, ast.Return):
            line = lines[node.lineno - 1]
            tail = line[node.end_col_offset:].lstrip()
            if (node.lineno != node.end_lineno or line[:node.col_offset].strip()
                    or (tail and not tail.startswith(b'#'))):
                return set()
            found.add(node.lineno)
        pending.extend(ast.iter_child_nodes(node))
    return found


def run_visible(suite, result, definition, lines):
    # Keep only a line number. Abandon the hint on ambiguity or incomplete coverage.
    filename = os.path.abspath(source)
    remaining = 8192
    seen = None

    def observe(frame, event, value):
        nonlocal remaining, seen
        remaining -= 1
        if remaining <= 0:
            sys.setprofile(None)
            return
        if event != 'return':
            return
        code = frame.f_code
        if (code.co_firstlineno == definition and code.co_name == symbol
                and os.path.abspath(code.co_filename) == filename):
            line = frame.f_lineno
            if value is None or line not in lines or seen not in (None, line):
                sys.setprofile(None)
            else:
                seen = line

    sys.setprofile(observe)
    try:
        suite.run(result)
        return seen if sys.getprofile() is observe else None
    finally:
        sys.setprofile(None)


hint = definition = None
changed = int(sys.stdin.buffer.readline())
allow_hint = json.loads(sys.stdin.buffer.readline())
required_modules = json.loads(sys.stdin.buffer.readline())
local_rule = json.loads(sys.stdin.buffer.readline())
baseline = sys.stdin.buffer.read()
sys.stdin.close()
if symbol:
    functions = [node for node in ast.parse(baseline).body
                 if isinstance(node, ast.FunctionDef) and node.name == symbol]
    if len(functions) != 1:
        reject(1, 'Expected one approved function.')
    target = functions[0]
    if changed:
        owners = [node for node in ast.walk(target)
                  if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef))
                  and node.lineno <= changed <= node.end_lineno]
        if owners != [target]:
            reject(1, 'Edit outside the approved function.')
    elif allow_hint:
        eligible = return_lines(target, baseline)
        if len(eligible) == 1:
            hint = next(iter(eligible))
        elif eligible and not target.decorator_list:
            definition = target.lineno
    del functions, target
if changed:
    try:
        validate(baseline, changed)
    except (ValueError, SyntaxError):
        reject(1, 'Unsupported return expression.')

if local_rule:
    import _thread
    import threading

    # Rust matched a single literal setting and a single import before staging.
    binding = ast.parse(baseline).body[0]
    setting = required_modules[0]
    constant = binding.names[0].name
    expected = ast.parse(Path(setting).read_bytes()).body[0].value.value

    source_path = os.path.realpath(source)
    policy_path = os.path.realpath(setting)
    valid = True
    seen = False
    starters = tuple(getattr(_thread, name) for name in ('start_new', 'start_new_thread', 'start_joinable_thread')
                     if hasattr(_thread, name))

    def audit(event, args):
        global valid
        if event == 'sys.setprofile' or event.startswith('_thread.start_'):
            valid = False

    def observe(frame, event, arg):
        global seen, valid
        # Only single-threaded suites can supply evidence for a local rule.
        if event == 'c_call' and any(arg is starter for starter in starters):
            valid = False
        if event != 'call' or frame.f_code.co_name != symbol or os.path.realpath(frame.f_code.co_filename) != source_path:
            return
        seen = True
        value = frame.f_globals.get(constant)
        policy = sys.modules.get(binding.module)
        if (type(frame.f_locals.get('x')) is not int or type(value) is not int or value != expected
                or os.path.realpath(getattr(policy, '__file__', '')) != policy_path):
            valid = False

    def reject_worker(*_):
        global valid
        valid = False
        sys.setprofile(None)

    if sys.getprofile() is not None:
        sys.exit(2)
    threading.setprofile(reject_worker)
    sys.setprofile(observe)
    # Install after our own registration. Any change before the verdict invalidates it.
    sys.addaudithook(audit)

del baseline, changed
sys.path[:0] = ['src', '.']
# Keep test output out of the controller protocol.
output = os.dup(1)
os.dup2(2, 1)
# CPython wraps standard streams with closefd=False. Close fd 0 after dup
# so it cannot be reused as the receipt channel.
os.close(0)
# Avoid silently resolving a top-level project import to a runner dependency.
module = Path(source.removeprefix('src/')).with_suffix('').parts[0]
if module in sys.modules or Path(test).stem in sys.modules:
    reject(output, 'Module name conflicts with a loaded Python module.')
loader = unittest.TestLoader()
suite = loader.discover(str(Path(test).parent), pattern=Path(test).name)
if loader.errors:
    reject(output, 'Test discovery failed while importing the project.')


def names(suite):
    for item in suite:
        if isinstance(item, unittest.TestSuite):
            yield from names(item)
        else:
            yield item.id()


class Result(unittest.TestResult):
    failed_line = None

    def locate(self, err):
        if not self.failures:
            frame = err[2]
            while frame:
                if os.path.realpath(frame.tb_frame.f_code.co_filename) == os.path.realpath(test):
                    self.failed_line = frame.tb_lineno
                frame = frame.tb_next

    def addFailure(self, test_case, err):
        self.locate(err)
        super().addFailure(test_case, err)

    def addSubTest(self, test_case, subtest, err):
        if err is not None and issubclass(err[0], test_case.failureException):
            self.locate(err)
        super().addSubTest(test_case, subtest, err)


ids = sorted(names(suite))
result = Result()
if local_rule:
    # An import-time call can invalidate the contract but cannot count as a test.
    seen = False
    if not valid or sys.getprofile() is not observe:
        sys.exit(2)
    suite.run(result)
    if not seen or not valid or sys.getprofile() is not observe:
        sys.exit(2)
    sys.setprofile(None)
    threading.setprofile(None)
elif definition is not None and sys.getprofile() is None:
    hint = run_visible(suite, result, definition, eligible)
else:
    suite.run(result)
# A failing setUpClass or setUpModule can prevent every test from starting.
if result.errors and result.testsRun != len(ids):
    reject(output, 'Test fixture failed before all tests could run.')
if local_rule:
    # Discovery puts the test directory first. Loading the approved file under
    # another name does not prove that the source imported its value.
    policy = sys.modules.get(binding.module)
    if os.path.realpath(getattr(policy, '__file__', '')) != os.path.realpath(setting):
        sys.exit(2)
loaded = set()
source_path = os.path.realpath(source)
for imported in list(sys.modules.values()):
    if not getattr(imported, '__file__', None):
        continue
    filename = os.path.realpath(imported.__file__)
    loaded.add(filename)
    if local_rule and filename == source_path:
        value = getattr(imported, constant, None)
        if type(value) is not int or value != expected:
            sys.exit(2)
if (source_path not in loaded or os.path.realpath(test) not in loaded
        or any(os.path.realpath(path) not in loaded for path in required_modules)
        or not ids or len(ids) != result.testsRun or result.skipped
        or result.expectedFailures or result.unexpectedSuccesses):
    sys.exit(2)
report = dict(tests=len(ids), suite=hashlib.sha256(json.dumps(ids).encode()).hexdigest(),
              failures=len(result.failures), passed=result.wasSuccessful())
if hint is not None:
    report['return_line'] = hint
if result.errors:
    report['errors'] = len(result.errors)
    report['failure'] = 'Exception during tests. Check variable names and operations.'
elif result.failures:
    report['failure'] = result.failures[0][1].splitlines()[-1][:256]
    if result.failed_line:
        report['failed_line'] = result.failed_line
os.write(output, json.dumps(report).encode())
