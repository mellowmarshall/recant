use super::{BrokenRewrite, Channel, LawId, Op, Op::*, Program, Rewrite};

fn batch(regions: Vec<Vec<Op>>, links: &[(usize, usize, usize)]) -> Program {
    Program {
        regions: regions.into_iter().enumerate().collect(),
        channels: links
            .iter()
            .map(|&(src, dst, capacity)| Channel { src, dst, capacity })
            .enumerate()
            .collect(),
    }
}

fn stream() -> Program {
    batch(
        vec![vec![Send(0, 0), Send(0, 1)], vec![Recv(0, 0), Recv(0, 1)]],
        &[(0, 1, 2)],
    )
}

fn path() -> Program {
    batch(
        vec![
            vec![Send(0, 0), Send(0, 1)],
            vec![Recv(0, 0), Send(1, 0), Recv(0, 0), Send(1, 0)],
            vec![Recv(1, 0), Recv(1, 1)],
        ],
        &[(0, 1, 1), (1, 2, 2)],
    )
}

pub(super) fn positive(id: LawId) -> (Program, Rewrite) {
    match id {
        LawId::Coalesce => (stream(), Rewrite::Coalesce(0)),
        LawId::ContractRelay => (path(), Rewrite::ContractRelay(1)),
        LawId::RetimeSwap => (
            batch(
                vec![
                    vec![AddImm(0, 1), XorReg(1, 2), Send(0, 0)],
                    vec![SwapReg(1, 2), Recv(0, 0)],
                ],
                &[(0, 1, 1)],
            ),
            Rewrite::RetimeSwap(0, 0),
        ),
    }
}

pub(super) fn negative(fault: BrokenRewrite) -> Program {
    use BrokenRewrite::*;
    let local = |a, b| batch(vec![vec![a, b]], &[]);
    match fault {
        Raw => local(AddImm(0, 1), XorReg(1, 0)),
        War => local(XorReg(1, 0), AddImm(0, 1)),
        Waw => local(AddImm(0, 1), XorReg(0, 1)),
        SameChannel => stream(),
        CommitFence => batch(
            vec![vec![Send(0, 0), Send(0, 1)], vec![Recv(0, 0), Commit(0)]],
            &[(0, 1, 2)],
        ),
        StatefulRelay => {
            let mut p = path();
            p.regions.get_mut(&1).unwrap().insert(1, AddImm(0, 1));
            p
        }
        Undersize => batch(
            vec![
                vec![Send(0, 0), Send(0, 1), Send(1, 2)],
                vec![Recv(1, 2), Recv(0, 0), Recv(0, 1)],
            ],
            &[(0, 1, 2), (0, 1, 1)],
        ),
    }
}
