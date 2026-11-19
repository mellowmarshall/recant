; GENERATED from crates/recant-lift-kernels/src/outputs.rs by crates/recant-lift (recant-ir32); do not edit
; ModuleID = 'outputs.89263c1361f97962-cgu.0'
source_filename = "outputs.89263c1361f97962-cgu.0"
target datalayout = "e-m:e-p:32:32-i64:64-n32-S128"
target triple = "riscv32"

; outputs::three_to_two
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local { i32, i32 } @_RNvCsbM2Ev23lQPK_7outputs12three_to_two(i32 noundef %a, i32 noundef %b, i32 noundef %c) unnamed_addr #0 !guid !2 {
start:
  %_0.i = add i32 %c, %a
  %_5 = xor i32 %c, %b
  %0 = insertvalue { i32, i32 } poison, i32 %_0.i, 0
  %1 = insertvalue { i32, i32 } %0, i32 %_5, 1
  ret { i32, i32 } %1
}

; outputs::twice
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(argmem: write)
define dso_local void @_RNvCsbM2Ev23lQPK_7outputs5twice(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([12 x i8]) align 4 captures(none) dereferenceable(12) initializes((0, 12)) %_0, i32 noundef %a, i32 noundef %b, i32 noundef %c) unnamed_addr #1 !guid !3 {
start:
  %_0.i = add i32 %b, %a
  store i32 %_0.i, ptr %_0, align 4
  %0 = getelementptr inbounds nuw i8, ptr %_0, i32 4
  store i32 %c, ptr %0, align 4
  %1 = getelementptr inbounds nuw i8, ptr %_0, i32 8
  store i32 %c, ptr %1, align 4
  ret void
}

; outputs::swap_add
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local { i32, i32 } @_RNvCsbM2Ev23lQPK_7outputs8swap_add(i32 noundef %a, i32 noundef %b) unnamed_addr #0 !guid !4 {
start:
  %_0.i2 = add i32 %b, %a
  %_0.i3 = tail call noundef i32 @llvm.fshl.i32(i32 %_0.i2, i32 %_0.i2, i32 5)
  %0 = insertvalue { i32, i32 } poison, i32 %b, 0
  %1 = insertvalue { i32, i32 } %0, i32 %_0.i3, 1
  ret { i32, i32 } %1
}

; outputs::drop_bits
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local { i32, i32 } @_RNvCsbM2Ev23lQPK_7outputs9drop_bits(i32 noundef %a, i32 noundef %b) unnamed_addr #0 !guid !5 {
start:
  %_3 = xor i32 %b, %a
  %_0.i = and i32 %b, 65535
  %0 = insertvalue { i32, i32 } poison, i32 %_3, 0
  %1 = insertvalue { i32, i32 } %0, i32 %_0.i, 1
  ret { i32, i32 } %1
}

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.fshl.i32(i32, i32, i32) #2

attributes #0 = { mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #1 = { mustprogress nofree noinline norecurse nosync nounwind willreturn memory(argmem: write) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #2 = { mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none) }

!llvm.ident = !{!0}
!llvm.module.flags = !{!1}

!0 = !{!"rustc version 1.100.0 (0ef1bc386 2026-11-09)"}
!1 = !{i32 1, !"target-abi", !"ilp32"}
!2 = !{i64 6883428436754891849}
!3 = !{i64 -810261744278531371}
!4 = !{i64 2782817860068605770}
!5 = !{i64 5568984015160327737}
