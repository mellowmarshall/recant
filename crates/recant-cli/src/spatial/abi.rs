use super::{args::Args, package};
use crate::{
    exit::Exit,
    stages::{fail, say},
};
use recant_cgen::spatial_abi::{
    emit_spatial_abi,
    spec::{ABI_VERSION, AbiError},
};
use recant_mir::spatial::SpatialProgram;
use recant_syntax::render::string;

pub(super) fn emit(program: &SpatialProgram, args: &Args) -> Result<(), Exit> {
    let name = package::stem(args)?;
    let abi = emit_spatial_abi(program, name).map_err(|e| match e {
        AbiError::Prefix => fail(Exit::Usage, format!("{e}: {name}")),
        AbiError::Overflow => fail(Exit::Limit, e),
        AbiError::Program(_) => fail(Exit::Compile, e),
    })?;
    let files = package::write(
        args,
        &[
            (format!("{name}.h"), &abi.header),
            (format!("{name}.c"), &abi.source),
            (format!("{name}.hpp"), &abi.cpp),
            (format!("{name}.py"), &abi.python),
        ],
    )?;
    let layout = abi.layout;
    let registers = layout.register_count;
    let capacity = layout.queue_capacity;
    let receipts = layout.receipt_count;
    if args.json {
        say(&format!(
            "{{\"schema\":\"recant.cli.spatial.abi.v1\",\"prefix\":{},\"abi_version\":{ABI_VERSION},\"register_count\":{registers},\"queue_capacity\":{capacity},\"receipt_count\":{receipts},{files}}}\n",
            string(name)
        ))
    } else {
        say(&format!(
            "Spatial ABI v{ABI_VERSION}  {registers} registers  {capacity} FIFO words  {receipts} receipts\n{files}\n"
        ))
    }
}
