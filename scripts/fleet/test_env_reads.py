"""Tests of recant's env-read command (scripts/fleet, #569): the repo's own
tracked files against fleet-shape.json, and inline shell/systemd cases for
bare export/readonly vs local/declare/typeset.
Run: python3 -m unittest discover -s scripts/fleet -p 'test_*.py'
"""

from __future__ import annotations

import json
import os
import unittest

import env_reads
import env_reads_shell

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


def shell_reads(files: dict[str, str]) -> dict[str, list[str]]:
    return env_reads_shell.reads("", list(files), files)


class RepoFleetReads(unittest.TestCase):
    def test_repo_reads_match_fleet_shape(self) -> None:
        found = env_reads.reads(ROOT)
        with open(os.path.join(ROOT, "fleet-shape.json"), encoding="utf-8") as fh:
            declared = json.load(fh)["env"]
        self.assertEqual(set(found), set(declared))
        self.assertIn("scripts/host-deps/setup.sh", found["LD_LIBRARY_PATH"])
        self.assertIn("crates/recant-lift/src/clang.rs", found["RECANT_CLANG"])
        self.assertIn("scripts/spice/setup.sh", found["RECANT_TOOLS"])


class ShellDeclarations(unittest.TestCase):
    def test_bare_export_and_readonly_do_not_hide_reads(self) -> None:
        for decl in (
            "export",
            "export -p;",  # no-op flag command before bare export below
            "export --",
            "readonly",
            "readonly --",
            "declare -x",
            "typeset -x",
            "declare -ax",
            "declare -i -x",
            "declare +x",
            "typeset +x",
            "declare -I",
            "typeset -I",
            "declare -r",
            "typeset -r",
            "declare -g",
            "typeset -g",
            "declare -p",
            "typeset -p",
            "declare -f",
            "declare -F",
            "local -p",
            "local -I",
            "local -r -I",
        ):
            line = f"{decl} NAME" if not decl.endswith(";") else f"{decl} export NAME"
            script = f'#!/usr/bin/env bash\n: "${{NAME:=default}}"\n{line}\necho "$NAME"\n'
            self.assertEqual(shell_reads({"run.sh": script}), {"NAME": ["run.sh"]}, decl)

    def test_bare_export_in_case_arm_or_sourced_helper_does_not_hide_read(self) -> None:
        in_case = (
            "#!/usr/bin/env bash\n"
            'case "$1" in\n'
            "  go) export TARGET_HOST ;;\n"
            "esac\n"
            'echo "${TARGET_HOST:-localhost}"\n'
        )
        self.assertEqual(shell_reads({"run.sh": in_case}), {"TARGET_HOST": ["run.sh"]})

        sourced = {
            "lib/common.sh": '#!/usr/bin/env bash\n: "${SHARED_ENDPOINT:=http://127.0.0.1}"\nexport SHARED_ENDPOINT\n',
            "bin/start.sh": '#!/usr/bin/env bash\n. lib/common.sh\necho "$SHARED_ENDPOINT"\n',
        }
        self.assertEqual(
            shell_reads(sourced),
            {"SHARED_ENDPOINT": ["lib/common.sh", "bin/start.sh"]},
        )

    def test_mixed_valued_and_bare_export_on_one_line(self) -> None:
        script = (
            "#!/usr/bin/env bash\n"
            ': "${KEPT_A:=1}"\n'
            ': "${KEPT_C:=3}"\n'
            'export KEPT_A SET_B=literal KEPT_C ENV_D="${ENV_D:-4}"\n'
            'echo "$KEPT_A" "$SET_B" "$KEPT_C" "$ENV_D"\n'
        )
        self.assertEqual(
            shell_reads({"run.sh": script}),
            {"ENV_D": ["run.sh"], "KEPT_A": ["run.sh"], "KEPT_C": ["run.sh"]},
        )

    def test_bare_local_declare_and_typeset_make_name_local(self) -> None:
        for decl in ("local", "local -r", "local -x", "declare", "typeset", "declare -a", "declare -A", "typeset -i", "declare --"):
            script = f'#!/usr/bin/env bash\n{decl} LOCAL_VAR\necho "$LOCAL_VAR"\n'
            self.assertEqual(shell_reads({"run.sh": script}), {}, decl)

    def test_valued_export_and_env_backed_local(self) -> None:
        valued = '#!/usr/bin/env bash\nexport FIXED_VAL=offscreen\necho "$FIXED_VAL"\n'
        self.assertEqual(shell_reads({"run.sh": valued}), {})

        backed = '#!/usr/bin/env bash\nlocal BACKED_VAL="${BACKED_VAL:-fallback}"\necho "$BACKED_VAL"\n'
        self.assertEqual(shell_reads({"run.sh": backed}), {"BACKED_VAL": ["run.sh"]})


class SystemdUnits(unittest.TestCase):
    def test_exec_lines_read_and_environment_assigns(self) -> None:
        unit = (
            "[Service]\n"
            "Environment=UNIT_OWNED=1\n"
            "ExecStart=/usr/bin/app --port ${SERVICE_PORT}\n"
        )
        self.assertEqual(shell_reads({"app.service": unit}), {"SERVICE_PORT": ["app.service"]})


if __name__ == "__main__":
    unittest.main()
