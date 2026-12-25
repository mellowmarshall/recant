use recant_emu::debug::Stop;
use recant_emu::machine::Trap;

use crate::debug_harness::{
    batch, err, inline, interactive, invalid, observed, ok, prompted, report, snapshot, trapped,
};
use crate::debug_stop_catalog::{FAMILIES, RevHorizon};

#[test]
fn reverse_family_stops_at_horizon() {
    for f in FAMILIES {
        let mut s = inline(f.horizon_prog, 100);
        assert!(
            matches!(
                s.cont().stop,
                Stop::Trap {
                    trap: Trap::THalt,
                    ..
                }
            ),
            "{}",
            f.rev_cmd
        );
        match f.rev_horizon {
            RevHorizon::ReversibleAfterBurn => {
                assert_eq!(
                    (f.run_rev)(&mut s),
                    report(1, (f.make_stop)(3)),
                    "{}",
                    f.rev_cmd
                );
                let held = snapshot(&s);
                let hit = trapped(0, 2, Trap::THorizon);
                assert_eq!((f.run_rev)(&mut s), hit, "{}", f.rev_cmd);
                assert_eq!((f.run_rev)(&mut s), hit, "{}", f.rev_cmd);
                assert_eq!(snapshot(&s), held, "{}", f.rev_cmd);
            }
            RevHorizon::MatchAt { pc, steps } => {
                let first = report(steps, (f.make_stop)(pc));
                assert_eq!((f.run_rev)(&mut s), first, "{}", f.rev_cmd);
                let held = snapshot(&s);
                let repeat = report(0, (f.make_stop)(pc));
                assert_eq!((f.run_rev)(&mut s), repeat, "{}", f.rev_cmd);
                assert_eq!(snapshot(&s), held, "{}", f.rev_cmd);
            }
            RevHorizon::MismatchAt { pc, steps } => {
                assert_eq!(
                    (f.run_rev)(&mut s),
                    trapped(steps, pc, Trap::THorizon),
                    "{}",
                    f.rev_cmd
                );
                let held = snapshot(&s);
                assert_eq!(
                    (f.run_rev)(&mut s),
                    trapped(0, pc, Trap::THorizon),
                    "{}",
                    f.rev_cmd
                );
                assert_eq!(snapshot(&s), held, "{}", f.rev_cmd);
            }
        }
    }
}

#[test]
fn watchpoint_and_breakpoint_win_over_family_stops() {
    for f in FAMILIES {
        let mut brk = inline(f.prog, 100);
        brk.add_break(f.land_pc).unwrap();
        let hit = (f.run_fwd)(&mut brk);
        assert_eq!(
            hit,
            report(f.first_steps, Stop::Breakpoint(f.land_pc)),
            "{}",
            f.fwd_cmd
        );
        if f.reversible {
            assert!(brk.delete_break(f.land_pc));
            brk.add_break(f.site_pc).unwrap();
            let rev = (f.run_rev)(&mut brk);
            assert_eq!(rev, report(1, Stop::Breakpoint(f.site_pc)), "{}", f.rev_cmd);
        }
        if let Some(target) = f.watch {
            let mut wp = inline(f.prog, 100);
            wp.add_watch(target).unwrap();
            let hit = (f.run_fwd)(&mut wp);
            assert_eq!(hit.steps, f.first_steps, "{}", f.fwd_cmd);
            assert!(
                matches!(hit.stop, Stop::Watchpoint(_)),
                "{}: {hit:?}",
                f.fwd_cmd
            );
            if f.reversible {
                let rev = (f.run_rev)(&mut wp);
                assert_eq!(rev.steps, 1, "{}", f.rev_cmd);
                assert!(
                    matches!(rev.stop, Stop::Watchpoint(_)),
                    "{}: {rev:?}",
                    f.rev_cmd
                );
            }
        }
    }
}

#[test]
fn disabled_points_let_family_stop_win() {
    for f in FAMILIES {
        let mut s = inline(f.prog, 100);
        s.add_break(f.land_pc).unwrap();
        s.set_break_enabled(f.land_pc, false);
        if let Some(target) = f.watch {
            let idx = s.add_watch(target).unwrap();
            s.set_watch_enabled(idx, false);
        }
        let expected = report(f.first_steps, (f.make_stop)(f.site_pc));
        assert_eq!((f.run_fwd)(&mut s), expected, "{}", f.fwd_cmd);
        if f.reversible {
            assert_eq!(
                (f.run_rev)(&mut s),
                report(1, (f.make_stop)(f.site_pc)),
                "{}",
                f.rev_cmd
            );
            s.set_break_enabled(f.land_pc, true);
            assert_eq!(
                (f.run_fwd)(&mut s),
                report(1, Stop::Breakpoint(f.land_pc)),
                "{}",
                f.fwd_cmd
            );
        } else {
            s.reset();
            s.set_break_enabled(f.land_pc, true);
            assert_eq!(
                (f.run_fwd)(&mut s),
                report(f.first_steps, Stop::Breakpoint(f.land_pc)),
                "{}",
                f.fwd_cmd
            );
        }
    }
}

#[test]
fn family_stops_honor_step_limit_and_traps() {
    for f in FAMILIES {
        let mut limited = inline(f.prog, 1);
        assert_eq!(
            (f.run_fwd)(&mut limited),
            report(1, Stop::Limit),
            "{}",
            f.fwd_cmd
        );
        assert_eq!(limited.position(), 1, "{}", f.fwd_cmd);
        assert_eq!(
            (f.run_fwd)(&mut limited),
            report(f.first_steps - 1, (f.make_stop)(f.site_pc)),
            "{}",
            f.fwd_cmd
        );

        let mut trap_s = inline(f.trap_prog, 100);
        let start = snapshot(&trap_s);
        assert_eq!(
            (f.run_fwd)(&mut trap_s),
            trapped(1, f.trap_pc, f.trap),
            "{}",
            f.fwd_cmd
        );
        assert_eq!(
            (f.run_fwd)(&mut trap_s),
            trapped(0, f.trap_pc, f.trap),
            "{}",
            f.fwd_cmd
        );
        assert_eq!(
            (f.run_rev)(&mut trap_s),
            report(1, Stop::Start),
            "{}",
            f.rev_cmd
        );
        assert_eq!(snapshot(&trap_s), start, "{}", f.fwd_cmd);
    }
}

#[test]
fn family_stops_record_prev_show_displays_and_repeat_in_terminal() {
    for f in FAMILIES {
        let mut s = inline(f.prog, 100);
        let cmd = format!("display {}; {}", f.display_expr, f.fwd_cmd);
        let shown = ok(&mut s, &cmd);
        assert!(shown.contains("displays:\n  1: "), "{}: {shown}", f.fwd_cmd);
        assert!(
            ok(&mut s, "status").contains("previous: step 0 | pc=0\n"),
            "{}",
            f.fwd_cmd
        );
        assert!(
            !ok(&mut s, "diff prev").contains("no changes"),
            "{}",
            f.fwd_cmd
        );
        assert!(
            ok(&mut s, "goto prev").starts_with("at step 0 | pc=0\ndisplays:\n  1: "),
            "{}",
            f.fwd_cmd
        );
        assert_eq!(s.position(), 0, "{}", f.fwd_cmd);

        let mut tty = inline(f.prog, 100);
        let text = interactive(&mut tty, &format!("{}\n\n", f.fwd_cmd));
        let stop_prefix = format!("{} at pc=", f.fwd_cmd);
        assert_eq!(tty.position(), f.second_pos, "{}: {text}", f.fwd_cmd);
        assert_eq!(
            text.matches(&stop_prefix).count(),
            2,
            "{}: {text}",
            f.fwd_cmd
        );

        let mut rev_tty = inline(f.prog, 100);
        ok(&mut rev_tty, "c");
        let rev_text = interactive(&mut rev_tty, &format!("{}\n\n", f.rev_cmd));
        assert_eq!(
            rev_text.matches(&stop_prefix).count(),
            2,
            "{}: {rev_text}",
            f.rev_cmd
        );

        let mut scripted = inline(f.prog, 100);
        let out = batch(&mut scripted, &format!("{}\n\n\n", f.fwd_cmd));
        assert_eq!(
            scripted.position(),
            i128::from(f.first_steps),
            "{}",
            f.fwd_cmd
        );
        assert_eq!(out.lines().count(), 1, "{}: {out}", f.fwd_cmd);
    }
}

#[test]
fn site_lists_only_inspect_and_bad_forms_keep_state() {
    for f in FAMILIES {
        let mut s = inline(f.prog, 100);
        let cmd = format!("display {}; {}", f.display_expr, f.fwd_cmd);
        ok(&mut s, &cmd);
        let before = observed(&mut s);
        let listed = ok(&mut s, f.list_cmd);
        assert!(
            listed.starts_with(f.first_site_line),
            "{}: {listed}",
            f.list_cmd
        );
        assert!(!listed.contains("displays:\n"), "{}: {listed}", f.list_cmd);
        assert_eq!(observed(&mut s), before, "{}", f.list_cmd);

        let mut alone = inline(f.prog, 100);
        let alone_text = interactive(&mut alone, &format!("{}\n\n\n", f.list_cmd));
        assert_eq!(alone.position(), 0, "{}", f.list_cmd);
        assert_eq!(
            alone_text,
            prompted(&[&listed, "", "", ""]),
            "{}",
            f.list_cmd
        );

        let mut after = inline(f.prog, 100);
        let script = format!("{}\n{}\n\n", f.fwd_cmd, f.list_cmd);
        let after_text = interactive(&mut after, &script);
        assert_eq!(
            after.position(),
            f.second_pos,
            "{}: {after_text}",
            f.list_cmd
        );
        assert_eq!(
            after_text.matches(&listed).count(),
            1,
            "{}: {after_text}",
            f.list_cmd
        );

        let bad_forms = [
            format!("{} 1", f.fwd_cmd),
            format!("{} 1", f.rev_cmd),
            format!("{} 1", f.list_cmd),
            format!("{}/x", f.fwd_cmd),
            format!("{}/x", f.rev_cmd),
            format!("{}/x", f.list_cmd),
            f.fwd_cmd.to_ascii_uppercase(),
            f.rev_cmd.to_ascii_uppercase(),
            f.list_cmd.to_ascii_uppercase(),
        ];
        for command in bad_forms {
            let name = command.split(' ').next().unwrap();
            assert_eq!(err(&mut s, &command), invalid(name), "{command}");
            assert_eq!(observed(&mut s), before, "{command}");
        }
    }
}
