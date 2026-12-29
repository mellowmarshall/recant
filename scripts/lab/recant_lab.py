#!/usr/bin/env python3
from __future__ import annotations

import argparse
import json
import socket
import sqlite3
import subprocess
import sys
from pathlib import Path
from typing import Any

try:
    from scripts.lab import db, ingest, query, rebuild, retry, schema
except ImportError:
    import db
    import ingest
    import query
    import rebuild
    import retry
    import schema


def _git_meta() -> tuple[str, str]:
    try:
        sha = (
            subprocess.check_output(
                ["git", "rev-parse", "--short=12", "HEAD"],
                stderr=subprocess.DEVNULL,
            )
            .decode()
            .strip()
        )
        branch = (
            subprocess.check_output(
                ["git", "rev-parse", "--abbrev-ref", "HEAD"],
                stderr=subprocess.DEVNULL,
            )
            .decode()
            .strip()
        )
        return sha, branch
    except (OSError, subprocess.SubprocessError):
        return "", ""


def _load_json_arg(raw: str | None, file_path: str | None, default: Any) -> Any:
    if file_path:
        with open(file_path, encoding="utf-8") as fh:
            return json.load(fh)
    if raw:
        return json.loads(raw)
    return default


def _cmd_init(args: argparse.Namespace) -> int:
    info = db.init_store(Path(args.root))
    print(json.dumps(info, indent=2, sort_keys=True))
    return 0


def _cmd_log_run(args: argparse.Namespace) -> int:
    payload: dict[str, Any] = {}
    if args.json:
        with open(args.json, encoding="utf-8") as fh:
            payload = json.load(fh)
    sha, branch = _git_meta()
    overrides = {
        "run_id": args.run_id,
        "host": args.host or payload.get("host") or socket.gethostname(),
        "git_sha": args.git_sha or payload.get("git_sha") or sha,
        "branch": args.branch or payload.get("branch") or branch,
        "engine": args.engine,
        "domain": args.domain,
        "pdk": args.pdk,
        "corner": args.corner,
        "verdict": args.verdict,
        "thread_link": args.thread_link,
        "notes": args.notes,
    }
    for k, v in overrides.items():
        if v is not None and v != "":
            payload[k] = v
    if args.params is not None:
        payload["params"] = json.loads(args.params)
    if args.metrics is not None:
        payload["metrics"] = json.loads(args.metrics)
    if args.artifact:
        existing = schema.clean_str_list(
            payload.get("artifact_paths"), "artifact_paths"
        )
        payload["artifact_paths"] = list(dict.fromkeys(existing + args.artifact))
    tags = [t.strip() for t in (args.tags or "").split(",") if t.strip()]
    root = Path(args.root)
    db.init_store(root)
    warnings = retry.check_retry(
        root,
        domain=str(payload.get("domain", "")),
        params=payload.get("params", payload.get("params_json", {})),
        tags=tags,
        exclude_run_id=str(payload.get("run_id", "")),
    )
    res = db.log_run(
        root, payload, force=args.force, reopen_reason=args.reopen_reason or ""
    )
    res["warnings"] = warnings
    if warnings["blocked"]:
        sys.stderr.write(
            "WARNING: "
            + query.format_retry_brief(warnings, str(payload.get("domain", "")))
            + "\n"
        )
    print(json.dumps(res, indent=2, sort_keys=True))
    return 0


def _cmd_log_card(args: argparse.Namespace) -> int:
    payload: dict[str, Any] = {}
    if args.json:
        with open(args.json, encoding="utf-8") as fh:
            payload = json.load(fh)
    overrides = {
        "card_id": args.card_id,
        "kind": args.kind,
        "domain": args.domain,
        "title": args.title,
        "summary": args.summary,
        "root_cause": args.root_cause,
        "reopen_condition": args.reopen_condition,
        "consensus": args.consensus,
        "validity_bounds": args.validity_bounds,
        "thread_link": args.thread_link,
    }
    for k, v in overrides.items():
        if v is not None:
            payload[k] = v
    if args.tags is not None:
        payload["tags"] = [t.strip() for t in args.tags.split(",") if t.strip()]
    if args.measured is not None:
        payload["measured"] = json.loads(args.measured)
    if args.evidence is not None:
        payload["evidence_ids"] = [
            e.strip() for e in args.evidence.split(",") if e.strip()
        ]
    res = db.log_card(
        Path(args.root),
        payload,
        force=args.force,
        reopen_reason=args.reopen_reason or "",
    )
    print(json.dumps(res, indent=2, sort_keys=True))
    return 0


def _cmd_link(args: argparse.Namespace) -> int:
    res = db.link_records(
        Path(args.root),
        {
            "src_id": args.src,
            "dst_id": args.dst,
            "relation": args.relation,
            "notes": args.notes or "",
        },
    )
    print(json.dumps(res, indent=2, sort_keys=True))
    return 0


def _cmd_query(args: argparse.Namespace) -> int:
    res = query.query_store(
        Path(args.root),
        domain=args.domain,
        tag=args.tag,
        kind=args.kind,
        verdict=args.verdict,
        text=args.text,
        limit=args.limit,
    )
    if args.format == "brief":
        filters = {
            "domain": args.domain,
            "tag": args.tag,
            "kind": args.kind,
            "verdict": args.verdict,
            "text": args.text,
        }
        print(query.format_brief(res, filters))
    else:
        print(json.dumps(res, indent=2, sort_keys=True))
    return 0


def _cmd_check_retry(args: argparse.Namespace) -> int:
    params = _load_json_arg(args.params, args.params_file, {})
    tags = [t.strip() for t in (args.tags or "").split(",") if t.strip()]
    res = retry.check_retry(
        Path(args.root),
        domain=args.domain or "",
        params=params,
        tags=tags,
    )
    if args.format == "brief":
        print(query.format_retry_brief(res, args.domain or ""))
    else:
        print(json.dumps(res, indent=2, sort_keys=True))
    return 2 if (args.strict and res["blocked"]) else 0


def _cmd_ingest(args: argparse.Namespace) -> int:
    src = Path(args.source_root) if args.source_root else Path(args.root)
    res = ingest.ingest_program(
        Path(args.root),
        source_root=src,
        include_cards=not args.skip_cards,
        overwrite_manual=args.overwrite_manual,
    )
    print(json.dumps(res, indent=2, sort_keys=True))
    return 0


def _cmd_rebuild(args: argparse.Namespace) -> int:
    res = rebuild.rebuild_db(
        Path(args.root),
        allow_missing=args.allow_missing,
        allow_shrink=args.allow_shrink,
    )
    print(json.dumps(res, indent=2, sort_keys=True))
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="recant_lab.py",
        description="Zero-daemon Research Memory System (SQLite + JSONL + HYP/WIN/DEAD cards).",
    )
    parser.add_argument(
        "--root",
        default=str(schema.DEFAULT_DATA_ROOT),
        help="Storage root directory (default: /data/Dev/recant)",
    )
    sub = parser.add_subparsers(dest="command", required=True)

    p_init = sub.add_parser(
        "init", help="Create or migrate lab.db and card directories"
    )
    p_init.set_defaults(func=_cmd_init)

    p_run = sub.add_parser(
        "log-run", help="Log an experiment run and check for dead ends"
    )
    p_run.add_argument("--json", help="Path to run JSON file")
    p_run.add_argument("--run-id")
    p_run.add_argument("--host")
    p_run.add_argument("--git-sha")
    p_run.add_argument("--branch")
    p_run.add_argument("--engine")
    p_run.add_argument("--domain")
    p_run.add_argument("--pdk")
    p_run.add_argument("--corner")
    p_run.add_argument("--params", help="JSON object of run parameters")
    p_run.add_argument("--metrics", help="JSON object of run metrics")
    p_run.add_argument("--verdict", choices=sorted(schema.VALID_VERDICTS))
    p_run.add_argument("--artifact", action="append", default=[])
    p_run.add_argument("--thread-link")
    p_run.add_argument("--notes")
    p_run.add_argument("--tags", help="Comma-separated tags for dead-end warning check")
    p_run.add_argument("--force", action="store_true")
    p_run.add_argument("--reopen-reason", default="")
    p_run.set_defaults(func=_cmd_log_run)

    p_card = sub.add_parser(
        "log-card", help="Create or update a WIN, DEAD, or HYP card"
    )
    p_card.add_argument("--json", help="Path to card JSON file")
    p_card.add_argument("--card-id")
    p_card.add_argument("--kind", choices=sorted(schema.VALID_CARD_KINDS))
    p_card.add_argument("--domain")
    p_card.add_argument("--tags", help="Comma-separated tags")
    p_card.add_argument("--title")
    p_card.add_argument("--summary")
    p_card.add_argument("--measured", help="JSON object of measured values")
    p_card.add_argument("--root-cause")
    p_card.add_argument("--reopen-condition")
    p_card.add_argument("--evidence", help="Comma-separated evidence run or card IDs")
    p_card.add_argument("--consensus")
    p_card.add_argument("--validity-bounds")
    p_card.add_argument("--thread-link")
    p_card.add_argument("--force", action="store_true")
    p_card.add_argument("--reopen-reason", default="")
    p_card.set_defaults(func=_cmd_log_card)

    p_link = sub.add_parser("link", help="Add a typed provenance edge")
    p_link.add_argument("--src", required=True)
    p_link.add_argument("--dst", required=True)
    p_link.add_argument(
        "--relation", required=True, choices=sorted(schema.VALID_RELATIONS)
    )
    p_link.add_argument("--notes", default="")
    p_link.set_defaults(func=_cmd_link)

    p_q = sub.add_parser("query", help="Query cards and runs")
    p_q.add_argument("--domain")
    p_q.add_argument("--tag")
    p_q.add_argument("--kind", choices=sorted(schema.VALID_CARD_KINDS))
    p_q.add_argument("--verdict", choices=sorted(schema.VALID_VERDICTS))
    p_q.add_argument("--text")
    p_q.add_argument("--limit", type=int, default=20)
    p_q.add_argument("--format", choices=("brief", "json"), default="brief")
    p_q.set_defaults(func=_cmd_query)

    p_chk = sub.add_parser(
        "check-retry",
        help="Check whether proposed run hits a failed hash or DEAD card",
    )
    p_chk.add_argument("--domain", default="")
    p_chk.add_argument("--params", help="JSON object of proposed parameters")
    p_chk.add_argument("--params-file", help="Path to JSON file of proposed parameters")
    p_chk.add_argument("--tags", default="", help="Comma-separated tags")
    p_chk.add_argument("--format", choices=("brief", "json"), default="brief")
    p_chk.add_argument("--strict", action="store_true", help="Exit 2 when blocked")
    p_chk.set_defaults(func=_cmd_check_retry)

    p_ing = sub.add_parser(
        "ingest-program",
        help="Deterministically ingest real program artifacts and cards",
    )
    p_ing.add_argument("--source-root", help="Read-only source root (default: --root)")
    p_ing.add_argument("--skip-cards", action="store_true")
    p_ing.add_argument("--overwrite-manual", action="store_true")
    p_ing.set_defaults(func=_cmd_ingest)

    p_reb = sub.add_parser(
        "rebuild", help="Rebuild lab.db from append-only JSONL mirrors"
    )
    p_reb.add_argument("--allow-missing", action="store_true")
    p_reb.add_argument("--allow-shrink", action="store_true")
    p_reb.set_defaults(func=_cmd_rebuild)
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        return int(args.func(args))
    except (ValueError, json.JSONDecodeError, sqlite3.Error, OSError) as exc:
        sys.stderr.write(f"error: {exc}\n")
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
