"""recant's own env-read scan (a copy of devtools' scripts/fleet/env_reads_shell.py) of its shell scripts and systemd units (devtools#980): part of the
repo's declared command, contracts.fleet.reads (scripts/fleet/env_reads.py). It was the host
playbook's scan (devtools#285, #1106); the host now judges only
the answer, so how recant finds its reads is recant's own (PLAYBOOK §1.2).

Complements the code shapes in env_reads.py,
so the command covers every shell script and systemd unit in the repo.

Rules:
1. Ambient weather (HOME, PATH, USER, CI, BASH_*, GITHUB_*, RUNNER_*, FLY_*,
   XDG_*, GIT_*, AWS_*, compiler/toolchain weather, agent sessions, and systemd
   runtime variables like STATE_DIRECTORY, CREDENTIALS_DIRECTORY) is filtered,
   and so are the variables bash itself sets or reads (PS1, HISTCONTROL,
   COMP_CWORD, SHELLOPTS: bash(1), Shell Variables), which are no deployment's.
2. In shell scripts, a variable assigned in the script or in a sourced script
   is a local variable unless it is environment-backed (VAR="${VAR:-default}").
   Only local (without -p or -I) and declare/typeset (without -x/+x, -r, -g, -p,
   -f, -F or -I) make a bare name local; a bare export or readonly hides no read.
3. Only uppercase names ([A-Z][A-Z0-9_]+) count as external environment reads.
4. Single-quoted strings in shell do not expand variables and are ignored.
5. In systemd unit files, Exec* variable interpolations are environment reads;
   Environment="VAR=value" is an assignment the unit holds, not a read.
6. Tests, fixtures, fuzz harnesses, and test-exclusive helpers are exempt.
"""

from __future__ import annotations

import os
import re


SHELL_EXT = re.compile(r"\.(sh|bash|hosts)$", re.I)
SYSTEMD_EXT = re.compile(r"\.(service|timer|socket|target)$", re.I)

AMBIENT = frozenset((
    "HOME PATH USER LOGNAME SHELL PWD OLDPWD TMPDIR TMP TEMP LANG LC_ALL TZ TERM HOSTNAME CI NODE_ENV "
    "NODE_OPTIONS DEV PROD MODE SSR BASE_URL XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME XDG_CACHE_HOME "
    "XDG_RUNTIME_DIR DISPLAY EDITOR PAGER CI GITHUB_ACTIONS GITHUB_REF GITHUB_SHA GITHUB_WORKSPACE "
    "GITHUB_OUTPUT GITHUB_ENV GITHUB_EVENT_NAME GITHUB_EVENT_PATH GITHUB_REPOSITORY GITHUB_RUN_ID GITHUB_RUN_NUMBER "
    "GITHUB_SERVER_URL RUNNER_OS RUNNER_ARCH RUNNER_NAME RUNNER_TEMP RUNNER_TOOL_CACHE RUNNER_WORKSPACE "
    "FLY_REGION FLY_APP_NAME FLY_MACHINE_ID FLY_ALLOC_ID FLY_MACHINE_VERSION FLY_IMAGE_REF "
    "FORCE_COLOR NO_COLOR UID EUID SHLVL IFS RANDOM SECONDS LINENO BASH_SOURCE BASH_VERSION BASH_REMATCH "
    "BASH_COMMAND _ PPID PIPESTATUS BASHPID STATE_DIRECTORY CREDENTIALS_DIRECTORY RUNTIME_DIRECTORY CACHE_DIRECTORY "
    "LOGS_DIRECTORY CONFIGURATION_DIRECTORY INVOCATION_ID JOURNAL_STREAM MAINPID LISTEN_FDS LISTEN_PID LISTEN_FDNAMES "
    "PKG_CONFIG_PATH LIBRARY_PATH LDFLAGS CFLAGS CXXFLAGS CPPFLAGS CC CXX AR LD GOOS GOARCH CGO_ENABLED GOPATH "
    "GOCACHE GOMODCACHE CARGO_HOME RUSTFLAGS PYTHONPATH PYTHONUNBUFFERED PYTHONDONTWRITEBYTECODE "
    "DBUS_SESSION_BUS_ADDRESS STY TMUX NODE_VERSION npm_config_user_agent JAVA_HOME ANDROID_HOME "
    "ANDROID_SDK_ROOT CLAUDE_SESSION_ID "
    "CLAUDE_CODE_SESSION_ID CODEX_SESSION_ID CODEX_COMPANION_SESSION_ID CODEX_THREAD_ID ANTIGRAVITY_CONVERSATION_ID "
    "AGY_CONVERSATION_ID AGY_SESSION_ID"
).split())

# bash(1), "Shell Variables": the shell sets these or reads them for its own
# behaviour, so a script that uses them reads no deployment's configuration.
BASH_OWN = frozenset((
    "BASH BASHOPTS BASHPID CDPATH MAIL MAILPATH OPTARG OPTIND PS0 PS1 PS2 PS3 PS4 COLUMNS LINES COMP_CWORD COMP_KEY COMP_LINE "
    "COMP_POINT COMP_TYPE COMP_WORDBREAKS COMP_WORDS COMPREPLY COPROC DIRSTACK EMACS ENV EPOCHREALTIME "
    "EPOCHSECONDS EXECIGNORE FCEDIT FIGNORE FUNCNAME FUNCNEST GLOBIGNORE GROUPS HISTCMD HISTCONTROL HISTFILE "
    "HISTFILESIZE HISTIGNORE HISTSIZE HISTTIMEFORMAT HOSTFILE HOSTTYPE IGNOREEOF INPUTRC INSIDE_EMACS MACHTYPE "
    "MAILCHECK MAPFILE OPTERR OSTYPE POSIXLY_CORRECT PROMPT_COMMAND PROMPT_DIRTRIM READLINE_ARGUMENT "
    "READLINE_LINE READLINE_MARK READLINE_POINT REPLY SHELLOPTS SRANDOM TIMEFORMAT TMOUT"
).split())

# What the ship queue sets for a repo's step (ship-queue/testdata/step-env.golden; the step-env suite
# holds the two equal): the queue's interface to a step, as GITHUB_* is Actions'. A step reads them;
# no repo declares them. Every other SHIP_QUEUE_ name is a setting someone may set: it is declared.
QUEUE_STEP_ENV = frozenset((
    "SHIP_QUEUE_BASE_REF SHIP_QUEUE_BASE_SHA SHIP_QUEUE_BASE_TREE SHIP_QUEUE_BODYFILE SHIP_QUEUE_BRANCH "
    "SHIP_QUEUE_CI SHIP_QUEUE_DATA_ROOT SHIP_QUEUE_GH_REPO SHIP_QUEUE_JOB SHIP_QUEUE_JOBS_BEHIND "
    "SHIP_QUEUE_ONTO SHIP_QUEUE_OVERRIDE_OK SHIP_QUEUE_PR SHIP_QUEUE_PRIMARY SHIP_QUEUE_REASON_FILE "
    "SHIP_QUEUE_REMOTE_CI SHIP_QUEUE_REPO SHIP_QUEUE_SELF SHIP_QUEUE_STAGE_MARK SHIP_QUEUE_STATE "
    "SHIP_QUEUE_TIP SHIP_QUEUE_WORKTREE"
).split())

_AMBIENT_PREFIXES = (
    "BASH_", "GITHUB_", "RUNNER_", "FLY_", "XDG_", "GIT_",
    "ASAN_", "UBSAN_", "MSAN_", "TSAN_", "LSAN_",
)

TEST_SUFFIX_PATTERN = '\\.(test|spec)\\.(ts|tsx|mts|cts|js|jsx|mjs|cjs|rs|py|sh|bash|go|c|h|cc|cpp|cxx|hpp|hh|hxx|cs|java|kt|kts|swift|rb|php|dart|ex|exs|scala|zig|lua|r|R|nf)$|_test\\.(ts|tsx|mts|cts|js|jsx|mjs|cjs|rs|py|sh|bash|go|c|h|cc|cpp|cxx|hpp|hh|hxx|cs|java|kt|kts|swift|rb|php|dart|ex|exs|scala|zig|lua|r|R|nf)$|(^|/)test[-_][^/]*\\.(ts|tsx|mts|cts|js|jsx|mjs|cjs|rs|py|sh|bash|go|c|h|cc|cpp|cxx|hpp|hh|hxx|cs|java|kt|kts|swift|rb|php|dart|ex|exs|scala|zig|lua|r|R|nf)$|(?-i:(?:^|/|_|(?=[A-Z]))Tests?)\\.(cs|java|kt|swift|scala|php)$'

_EXEMPT = re.compile(
    r"(^|/)(tests?|__tests__|fixtures?|fuzz|vendor|third_party)/|^e2e/tests/|"
    + TEST_SUFFIX_PATTERN
    + r"|(^|/)test[-_][^/]*\.(sh|bash)$|(^|/)[^/]+-cases\.(sh|bash)$"
)


def is_shell(rel: str, text: str) -> bool:
    if SHELL_EXT.search(rel):
        return True
    return "." not in os.path.basename(rel) and bool(re.match(r"^#!\s*/.*\b(bash|sh)\b", text.split("\n", 1)[0]))


def is_systemd(rel: str) -> bool:
    return bool(SYSTEMD_EXT.search(rel))


# Names under an ambient prefix that a deployment sets: a credential, never the platform's metadata.
DEPLOYMENT_SET = frozenset(("GITHUB_TOKEN",))


def is_ambient(name: str) -> bool:
    if name in DEPLOYMENT_SET:
        return False
    return name in AMBIENT or name in BASH_OWN or name in QUEUE_STEP_ENV or any(name.startswith(p) for p in _AMBIENT_PREFIXES)


def split_commands(line: str) -> list[str]:
    """Split line on ';' outside quotes."""
    parts: list[str] = []
    current: list[str] = []
    in_single = False
    in_double = False
    i = 0
    while i < len(line):
        c = line[i]
        if c == "'" and not in_double:
            in_single = not in_single
            current.append(c)
        elif c == '"' and not in_single:
            if i > 0 and line[i - 1] == '\\':
                pass
            else:
                in_double = not in_double
            current.append(c)
        elif c == ';' and not in_single and not in_double:
            parts.append("".join(current).strip())
            current = []
        else:
            current.append(c)
        i += 1
    if current:
        parts.append("".join(current).strip())
    return parts


def tokenize_command(cmd: str) -> list[str]:
    """Split command into whitespace-separated tokens, respecting quotes and $(...)."""
    tokens: list[str] = []
    current: list[str] = []
    in_sq = False
    in_dq = False
    paren_depth = 0
    i = 0
    while i < len(cmd):
        c = cmd[i]
        if c == "'" and not in_dq:
            in_sq = not in_sq
            current.append(c)
        elif c == '"' and not in_sq:
            if i > 0 and cmd[i - 1] == '\\':
                pass
            else:
                in_dq = not in_dq
            current.append(c)
        elif c == '(' and not in_sq and not in_dq:
            paren_depth += 1
            current.append(c)
        elif c == ')' and not in_sq and not in_dq and paren_depth > 0:
            paren_depth -= 1
            current.append(c)
        elif c in ' \t' and not in_sq and not in_dq and paren_depth == 0:
            if current:
                tokens.append("".join(current))
                current = []
        else:
            current.append(c)
        i += 1
    if current:
        tokens.append("".join(current))
    return tokens


def strip_single_quotes(text: str) -> str:
    """In bash, variables inside single quotes are not expanded."""
    return re.sub(r"'[^']*'", "''", text)


def parse_shell(rel: str, text: str, root: str | None = None) -> tuple[set[str], set[str], set[str]]:
    """(assigned_locals, env_backed, reads)"""
    assigned: set[str] = set()
    env_backed: set[str] = set()
    all_reads: set[str] = set()
    if rel.endswith(".hosts"):
        for line in text.splitlines():
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            for part in line.split("|"):
                part = part.strip()
                if re.match(r"^[A-Z][A-Z0-9_]+$", part):
                    all_reads.add(part)
        return assigned, env_backed, all_reads

    for raw_line in text.splitlines():
        line_clean = raw_line.strip()
        if not line_clean or line_clean.startswith("#"):
            continue

        commands = split_commands(raw_line)
        for cmd in commands:
            cmd = cmd.strip()
            if not cmd or cmd.startswith("#"):
                continue

            tokens = tokenize_command(cmd)
            if not tokens:
                continue

            idx = 0
            if "=" not in tokens[0] and tokens[0].endswith(")"):
                idx = 1
            if idx >= len(tokens):
                continue

            first = tokens[idx]
            if first in ("local", "export", "readonly", "declare", "typeset"):
                opts = [t for t in tokens[idx + 1:] if t.startswith(("-", "+"))]
                # A bare `export NAME` or `readonly NAME` (or `declare`/`typeset` with `-x`/`+x`/`-r`/`-g`/`-p`/`-f`/`-F`/`-I`,
                # or `local` with `-p`/`-I`) gives no value: NAME still comes from the environment (`: "${NAME:=default}"; export NAME`, #569).
                bare_is_local = (
                    first == "local" and not any(any(c in o[1:] for c in "pI") for o in opts)
                ) or (
                    first in ("declare", "typeset")
                    and not any(any(c in o[1:] for c in "xrgpfFI") for o in opts)
                )
                for t in tokens[idx + 1:]:
                    if t.startswith(("-", "+")):
                        continue
                    m = re.match(r"^([A-Za-z_][A-Za-z0-9_]*)\+?=(.*)$", t)
                    if m:
                        varname = m.group(1)
                        val = m.group(2)
                        if varname not in assigned:
                            if re.search(rf"(?<![a-zA-Z0-9_])\$\{{?{re.escape(varname)}(?:[:?=#%/-][^}}]*|\b}}|\b)", val):
                                env_backed.add(varname)
                            else:
                                assigned.add(varname)
                    elif bare_is_local and re.match(r"^[A-Za-z_][A-Za-z0-9_]*$", t):
                        assigned.add(t)
            elif "=" in first:
                for t in tokens[idx:]:
                    m = re.match(r"^([A-Za-z_][A-Za-z0-9_]*)\+?=(.*)$", t)
                    if m:
                        varname = m.group(1)
                        val = m.group(2)
                        if varname not in assigned:
                            if re.search(rf"(?<![a-zA-Z0-9_])\$\{{?{re.escape(varname)}(?:[:?=#%/-][^}}]*|\b}}|\b)", val):
                                env_backed.add(varname)
                            else:
                                assigned.add(varname)
                    else:
                        break

            # Read / mapfile / readarray assignments
            if first in ("read", "mapfile", "readarray"):
                i = 1
                while i < len(tokens):
                    w = tokens[i]
                    if w.startswith("-"):
                        if w in ("-d", "-u", "-n", "-p", "-t", "-O", "-C", "-c"):
                            i += 2
                            continue
                        elif any(w.startswith(f) for f in ("-d", "-u", "-n", "-p")):
                            i += 1
                            continue
                    elif re.match(r"^[A-Za-z_][A-Za-z0-9_]*$", w):
                        assigned.add(w)
                    i += 1

            for m in re.finditer(r"\bfor\s+([A-Za-z_][A-Za-z0-9_]*)\s+in\b", cmd):
                assigned.add(m.group(1))
            for m in re.finditer(r"\bfor\s*\(\(\s*([A-Za-z_][A-Za-z0-9_]*)\s*=", cmd):
                assigned.add(m.group(1))

            # Reads: strip single quotes first so awk '{print $NF}' is not parsed as variable read
            cmd_no_sq = strip_single_quotes(cmd)
            for m in re.finditer(r"\$\{!?#?([A-Za-z_][A-Za-z0-9_]*)(?:[:?=#%/-][^}]*)?\}", cmd_no_sq):
                varname = m.group(1)
                if "." not in varname:
                    all_reads.add(varname)
            for m in re.finditer(r"(?<![\w$])\$([A-Za-z_][A-Za-z0-9_]*)\b", cmd_no_sq):
                all_reads.add(m.group(1))

    # If the script evaluates output from a generator script run with --shell,
    # parse the generator script for keys it exports.
    if root and ("eval" in text or "--shell" in text):
        for gen_match in re.finditer(r"(?:node|python3?|bash|sh)\s+([^\s;|\)]+\.(?:mjs|js|py|sh))\s+--shell", text):
            gen_rel = gen_match.group(1)
            candidates = [
                os.path.normpath(os.path.join(root, gen_rel)),
                os.path.normpath(os.path.join(root, os.path.dirname(rel), gen_rel))
            ]
            for c_path in candidates:
                if os.path.isfile(c_path):
                    try:
                        with open(c_path, encoding="utf-8", errors="replace") as f:
                            gen_text = f.read()
                        for k in re.findall(r"([A-Z][A-Z0-9_]+)\s*:", gen_text):
                            assigned.add(k)
                        for k in re.findall(r"([A-Z][A-Z0-9_]+)=", gen_text):
                            assigned.add(k)
                    except OSError:
                        pass
                    break

    return assigned, env_backed, all_reads


def parse_systemd(rel: str, text: str) -> set[str]:
    """Environment names a systemd unit's Exec* lines interpolate."""
    reads: set[str] = set()
    for line in text.splitlines():
        line = line.strip()
        if not line or line.startswith(("#", ";")):
            continue
        # Environment=NAME=value sets NAME for the service to a value the unit itself holds: an
        # assignment, never a read (systemd expands no $ there). The program's reads of it are in
        # its own code (devtools#1106: exp's AWS_DEFAULT_REGION=auto for the aws CLI).
        if line.startswith(("ExecStart", "ExecStop", "ExecReload", "ExecStartPre", "ExecStartPost")):
            val = line.split("=", 1)[1]
            for m in re.finditer(r"\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?", val):
                v = m.group(1)
                if not is_ambient(v):
                    reads.add(v)
    return reads


def reads(root: str, listed: list[str], texts: dict[str, str] | None = None) -> dict[str, list[str]]:
    """env name -> source files (shell scripts, systemd units) that read it."""
    shell_assigned: dict[str, set[str]] = {}
    environment_backed: set[str] = set()
    sources: dict[str, set[str]] = {}
    sourced_by: dict[str, set[str]] = {}
    file_all_reads: dict[str, set[str]] = {}
    all_env_reads: dict[str, list[str]] = {}

    for rel in listed:
        if _EXEMPT.search(rel):
            continue
        text = texts.get(rel) if texts else None
        if text is None:
            try:
                with open(os.path.join(root, rel), encoding="utf-8", errors="replace") as f:
                    text = f.read()
            except OSError:
                continue

        if is_shell(rel, text):
            assigned, env_b, all_r = parse_shell(rel, text, root)
            shell_assigned[rel] = assigned
            environment_backed |= env_b
            file_all_reads[rel] = all_r
            rel_dir = os.path.dirname(rel)

            # Direct sourcing: . file.sh or source file.sh
            for m in re.finditer(r"""^\s*(?:\.|\bsource)\s+["']?(?:\$\([^)]+\)[/\\]|\$\{[^}]+\}[/\\]|\$[A-Za-z_][A-Za-z0-9_]*[/\\])?([^"'\s;$]+\.sh)["']?""", text, re.M):
                target_path = m.group(1)
                target_rel = os.path.normpath(os.path.join(rel_dir, target_path))
                sources.setdefault(rel, set()).add(target_rel)
                sourced_by.setdefault(target_rel, set()).add(rel)

            # Loop sourcing: for f in file1.sh file2.sh; do . ...; done
            for m in re.finditer(r"for\s+\w+\s+in\s+([^;]+);\s*do(?:[^\n]*\n)*?[^\n]*\b(?:\.|\bsource)\b", text):
                for item in m.group(1).split():
                    clean = item.strip("'\"")
                    if clean.endswith(".sh"):
                        target_rel = os.path.normpath(os.path.join(rel_dir, clean))
                        sources.setdefault(rel, set()).add(target_rel)
                        sourced_by.setdefault(target_rel, set()).add(rel)

        elif is_systemd(rel):
            for var in parse_systemd(rel, text):
                if re.match(r"^[A-Z][A-Z0-9_]+$", var):
                    all_env_reads.setdefault(var, []).append(rel)

    # Exclude files that are only sourced by test/exempt files
    test_callers_only = set()
    for target_rel, callers in sourced_by.items():
        if callers and all(_EXEMPT.search(c) for c in callers):
            test_callers_only.add(target_rel)

    def assigned_in_family(f: str, var: str, seen: set | None = None) -> bool:
        if seen is None:
            seen = set()
        if f in seen:
            return False
        if var in shell_assigned.get(f, set()):
            return True
        path = seen | {f}
        for s in sources.get(f, set()):
            if assigned_in_family(s, var, path):
                return True
        parents = sourced_by.get(f, set())
        if parents and all(assigned_in_family(p, var, path) for p in parents):
            return True
        return False

    for rel, r_set in file_all_reads.items():
        if rel in test_callers_only:
            continue
        for var in r_set:
            if is_ambient(var):
                continue
            if var not in environment_backed and assigned_in_family(rel, var):
                continue
            if re.match(r"^[A-Z][A-Z0-9_]+$", var):
                if rel not in all_env_reads.setdefault(var, []):
                    all_env_reads[var].append(rel)

    return all_env_reads


