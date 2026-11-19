; GENERATED from crates/recant-lift-kernels/src/gaps.rs by crates/recant-lift (recant-ir32); do not edit
; ModuleID = 'gaps.750f8c07190d2afe-cgu.0'
source_filename = "gaps.750f8c07190d2afe-cgu.0"
target datalayout = "e-m:e-p:32:32-i64:64-n32-S128"
target triple = "riscv32"

@alloc_21ca5b1996d59439ece27b757b4f7e45 = private unnamed_addr constant [39 x i8] c"crates/recant-lift-kernels/src/gaps.rs\00", align 1, !guid !0
@alloc_8743501725176b0ce798fc61a0a52ae4 = private unnamed_addr constant [5 x i8] c"b > a", align 1, !guid !1
@alloc_85599ca32c9238e38f6557c5dc851f56 = private unnamed_addr constant <{ ptr, [12 x i8] }> <{ ptr @alloc_21ca5b1996d59439ece27b757b4f7e45, [12 x i8] c"&\00\00\00\C7\00\00\00\09\00\00\00" }>, align 4, !guid !2
@alloc_3cad195674ae5e5eceb4a53a53391f2f = private unnamed_addr constant <{ ptr, [12 x i8] }> <{ ptr @alloc_21ca5b1996d59439ece27b757b4f7e45, [12 x i8] c"&\00\00\00\BE\00\00\00\05\00\00\00" }>, align 4, !guid !3
@alloc_0f333bd5763ee20df3055d9cf746480a = private unnamed_addr constant [3 x i8] c"acc", align 1, !guid !4
@alloc_8754cc6c723206fcca1860b60f554f27 = private unnamed_addr constant <{ ptr, [12 x i8] }> <{ ptr @alloc_21ca5b1996d59439ece27b757b4f7e45, [12 x i8] c"&\00\00\00\D4\00\00\00\0D\00\00\00" }>, align 4, !guid !5

; gaps::ops_divide
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvCsa36UGBlHIuM_4gaps10ops_divide(i32 noundef %a, i32 noundef %b, i16 noundef zeroext %c, i8 noundef zeroext %d) unnamed_addr #0 !guid !8 {
start:
  %m = urem i8 %d, 7
  %0 = or i8 %d, 1
  %_10 = zext i8 %0 to i16
  %n = udiv i16 %c, %_10
  %_7 = or i32 %b, 1
  %d3 = udiv i32 %a, %_7
  %1 = mul i32 %d3, %_7
  %r.decomposed = sub i32 %a, %1
  %q = udiv i32 %a, 10
  %_0.i8 = tail call noundef i32 @llvm.fshl.i32(i32 %r.decomposed, i32 %r.decomposed, i32 3)
  %_0.i7 = zext i16 %n to i32
  %_0.i6 = zext nneg i8 %m to i32
  %_20 = shl nuw nsw i32 %_0.i6, 16
  %_0.i9 = tail call noundef i32 @llvm.fshl.i32(i32 %d3, i32 %d3, i32 11)
  %_17 = xor i32 %_20, %q
  %_16 = xor i32 %_17, %_0.i7
  %_15 = xor i32 %_16, %_0.i8
  %_0 = xor i32 %_15, %_0.i9
  ret i32 %_0
}

; gaps::ops_divide8
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i8 @_RNvCsa36UGBlHIuM_4gaps11ops_divide8(i8 noundef zeroext %a, i8 noundef zeroext %b) unnamed_addr #0 !guid !9 {
start:
  %d = or i8 %b, 1
  %_8 = xor i8 %d, 2
  %_4 = udiv i8 %a, %d
  %_7 = urem i8 %a, %_8
  %_0.i2 = tail call noundef i8 @llvm.fshl.i8(i8 %_7, i8 %_7, i8 4)
  %_0 = xor i8 %_0.i2, %_4
  ret i8 %_0
}

; gaps::panic_guard
; Function Attrs: noinline nounwind
define dso_local noundef i8 @_RNvCsa36UGBlHIuM_4gaps11panic_guard(i8 noundef zeroext %a, i8 noundef zeroext %b) unnamed_addr #1 !guid !10 {
start:
  %_3 = icmp ugt i8 %b, %a
  br i1 %_3, label %bb1, label %bb3, !prof !11

bb3:                                              ; preds = %start
  %_0 = sub nuw i8 %a, %b
  ret i8 %_0

bb1:                                              ; preds = %start
; call core::panicking::panic_fmt
  tail call void @_RNvNtCsfdHVUBLYipf_4core9panicking9panic_fmt(ptr noundef nonnull @alloc_8743501725176b0ce798fc61a0a52ae4, ptr noundef nonnull inttoptr (i32 11 to ptr), ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16) @alloc_85599ca32c9238e38f6557c5dc851f56) #6
  unreachable
}

; gaps::wrong_bound
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvCsa36UGBlHIuM_4gaps11wrong_bound(i32 noundef %x, i32 noundef %n) unnamed_addr #2 !guid !12 {
start:
  %_54.not = icmp eq i32 %n, 0
  br i1 %_54.not, label %bb3, label %bb2

bb3:                                              ; preds = %bb2, %start
  %s.sroa.0.0.lcssa = phi i32 [ 0, %start ], [ %0, %bb2 ]
  ret i32 %s.sroa.0.0.lcssa

bb2:                                              ; preds = %start, %bb2
  %s.sroa.0.07 = phi i32 [ %0, %bb2 ], [ 0, %start ]
  %m.sroa.0.06 = phi i32 [ %1, %bb2 ], [ 1, %start ]
  %i.sroa.0.05 = phi i32 [ %2, %bb2 ], [ 0, %start ]
  %_7 = and i32 %m.sroa.0.06, %x
  %0 = xor i32 %s.sroa.0.07, %_7
  %1 = shl i32 %m.sroa.0.06, 1
  %2 = add nuw i32 %i.sroa.0.05, 1
  %exitcond.not = icmp eq i32 %2, %n
  br i1 %exitcond.not, label %bb3, label %bb2
}

; gaps::panic_divide
; Function Attrs: noinline nounwind
define dso_local noundef i8 @_RNvCsa36UGBlHIuM_4gaps12panic_divide(i8 noundef zeroext %a, i8 noundef zeroext %b) unnamed_addr #1 !guid !13 {
start:
  %_3 = icmp eq i8 %b, 0
  br i1 %_3, label %panic, label %bb1

bb1:                                              ; preds = %start
  %_0 = udiv i8 %a, %b
  ret i8 %_0

panic:                                            ; preds = %start
; call core::panicking::panic_const::panic_const_div_by_zero
  tail call void @_RNvNtNtCsfdHVUBLYipf_4core9panicking11panic_const23panic_const_div_by_zero(ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16) @alloc_3cad195674ae5e5eceb4a53a53391f2f) #6
  unreachable
}

; gaps::panic_in_loop
; Function Attrs: noinline nounwind
define dso_local noundef i32 @_RNvCsa36UGBlHIuM_4gaps13panic_in_loop(i32 noundef %0, i32 noundef %1) unnamed_addr #1 !guid !14 {
start:
  %2 = icmp eq i32 %0, 0
  br i1 %2, label %bb7, label %bb2

bb7:                                              ; preds = %bb5, %start
  %k.sroa.0.0.lcssa = phi i32 [ %1, %start ], [ %4, %bb5 ]
  ret i32 %k.sroa.0.0.lcssa

bb2:                                              ; preds = %start, %bb5
  %x.sroa.0.08 = phi i32 [ %5, %bb5 ], [ %0, %start ]
  %k.sroa.0.07 = phi i32 [ %4, %bb5 ], [ %1, %start ]
  %_4 = and i32 %k.sroa.0.07, 255
  %3 = icmp eq i32 %_4, 255
  br i1 %3, label %bb3, label %bb5, !prof !11

bb3:                                              ; preds = %bb2
; call core::panicking::panic_fmt
  tail call void @_RNvNtCsfdHVUBLYipf_4core9panicking9panic_fmt(ptr noundef nonnull @alloc_0f333bd5763ee20df3055d9cf746480a, ptr noundef nonnull inttoptr (i32 7 to ptr), ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16) @alloc_8754cc6c723206fcca1860b60f554f27) #6
  unreachable

bb5:                                              ; preds = %bb2
  %_0.i5 = tail call noundef i32 @llvm.fshl.i32(i32 %k.sroa.0.07, i32 %k.sroa.0.07, i32 3)
  %4 = xor i32 %_0.i5, %x.sroa.0.08
  %5 = lshr i32 %x.sroa.0.08, 8
  %6 = icmp eq i32 %5, 0
  br i1 %6, label %bb7, label %bb2
}

; gaps::shift_in_loop
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvCsa36UGBlHIuM_4gaps13shift_in_loop(i32 noundef %0, i32 noundef %1) unnamed_addr #2 !guid !15 {
start:
  %2 = icmp eq i32 %0, 0
  br i1 %2, label %bb7, label %bb2

bb7:                                              ; preds = %bb5, %start
  %k.sroa.0.0.lcssa = phi i32 [ %1, %start ], [ %6, %bb5 ]
  ret i32 %k.sroa.0.0.lcssa

bb2:                                              ; preds = %start, %bb5
  %x.sroa.0.09 = phi i32 [ %7, %bb5 ], [ %0, %start ]
  %k.sroa.0.08 = phi i32 [ %6, %bb5 ], [ %1, %start ]
  %_5 = xor i32 %x.sroa.0.09, %k.sroa.0.08
  %3 = or i32 %_5, -2147483648
  br label %bb3

bb3:                                              ; preds = %bb3, %bb2
  %y.sroa.0.0 = phi i32 [ %3, %bb2 ], [ %5, %bb3 ]
  %_8 = and i32 %y.sroa.0.0, 1
  %4 = icmp eq i32 %_8, 0
  %5 = lshr exact i32 %y.sroa.0.0, 1
  br i1 %4, label %bb3, label %bb5

bb5:                                              ; preds = %bb3
  %_0.i7 = tail call noundef i32 @llvm.fshl.i32(i32 %k.sroa.0.08, i32 %k.sroa.0.08, i32 5)
  %6 = xor i32 %y.sroa.0.0, %_0.i7
  %7 = lshr i32 %x.sroa.0.09, 8
  %8 = icmp eq i32 %7, 0
  br i1 %8, label %bb7, label %bb2
}

; gaps::ops_const_loop
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvCsa36UGBlHIuM_4gaps14ops_const_loop(i32 noundef %0) unnamed_addr #2 !guid !16 {
start:
  br label %bb5

bb5:                                              ; preds = %start, %bb5
  %x.sroa.0.06 = phi i32 [ %0, %start ], [ %2, %bb5 ]
  %iter.sroa.0.05 = phi i32 [ 0, %start ], [ %spec.select, %bb5 ]
  %spec.select = add nuw nsw i32 %iter.sroa.0.05, 1
  %_9 = lshr i32 %x.sroa.0.06, 1
  %_11 = shl i32 %x.sroa.0.06, 3
  %1 = xor i32 %_11, %_9
  %2 = xor i32 %1, %iter.sroa.0.05
  %exitcond.not = icmp eq i32 %spec.select, 40
  br i1 %exitcond.not, label %bb6, label %bb5

bb6:                                              ; preds = %bb5
  ret i32 %2
}

; gaps::refused_nested
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvCsa36UGBlHIuM_4gaps14refused_nested(i32 noundef %0, i32 noundef %1) unnamed_addr #2 !guid !17 {
start:
  %2 = icmp eq i32 %0, 0
  br i1 %2, label %bb8, label %bb3.preheader

bb3.preheader:                                    ; preds = %start, %bb6
  %x.sroa.0.013 = phi i32 [ %4, %bb6 ], [ %0, %start ]
  %y.sroa.0.012 = phi i32 [ %_0.i8, %bb6 ], [ %1, %start ]
  %n.sroa.0.011 = phi i32 [ %n.sroa.0.1.lcssa, %bb6 ], [ 0, %start ]
  %3 = icmp eq i32 %y.sroa.0.012, 0
  br i1 %3, label %bb6, label %bb4

bb8:                                              ; preds = %bb6, %start
  %n.sroa.0.0.lcssa = phi i32 [ 0, %start ], [ %n.sroa.0.1.lcssa, %bb6 ]
  ret i32 %n.sroa.0.0.lcssa

bb6:                                              ; preds = %bb4, %bb3.preheader
  %n.sroa.0.1.lcssa = phi i32 [ %n.sroa.0.011, %bb3.preheader ], [ %_0.i7, %bb4 ]
  %_0.i8 = tail call noundef i32 @llvm.fshl.i32(i32 %y.sroa.0.012, i32 %y.sroa.0.012, i32 3)
  %4 = lshr i32 %x.sroa.0.013, 1
  %5 = icmp eq i32 %4, 0
  br i1 %5, label %bb8, label %bb3.preheader

bb4:                                              ; preds = %bb3.preheader, %bb4
  %n.sroa.0.110 = phi i32 [ %_0.i7, %bb4 ], [ %n.sroa.0.011, %bb3.preheader ]
  %z.sroa.0.09 = phi i32 [ %6, %bb4 ], [ %y.sroa.0.012, %bb3.preheader ]
  %_7 = xor i32 %z.sroa.0.09, %x.sroa.0.013
  %_0.i7 = add i32 %n.sroa.0.110, %_7
  %6 = lshr i32 %z.sroa.0.09, 1
  %7 = icmp eq i32 %6, 0
  br i1 %7, label %bb6, label %bb4
}

; gaps::ops_branch_loop
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvCsa36UGBlHIuM_4gaps15ops_branch_loop(i32 noundef %0, i32 noundef %1) unnamed_addr #2 !guid !18 {
start:
  %2 = icmp eq i32 %0, 0
  br i1 %2, label %bb10, label %bb2

bb10:                                             ; preds = %bb9, %start
  %k.sroa.0.0.lcssa = phi i32 [ %1, %start ], [ %k.sroa.0.1, %bb9 ]
  ret i32 %k.sroa.0.0.lcssa

bb2:                                              ; preds = %start, %bb9
  %x.sroa.0.014 = phi i32 [ %5, %bb9 ], [ %0, %start ]
  %k.sroa.0.013 = phi i32 [ %k.sroa.0.1, %bb9 ], [ %1, %start ]
  %_4 = and i32 %x.sroa.0.014, 1
  %.not = icmp eq i32 %_4, 0
  br i1 %.not, label %bb8, label %bb3

bb3:                                              ; preds = %bb2
  %_0.i12 = tail call noundef i32 @llvm.fshl.i32(i32 %k.sroa.0.013, i32 %k.sroa.0.013, i32 5)
  %_0.i11 = mul i32 %_0.i12, -1640531535
  %3 = xor i32 %_0.i11, %x.sroa.0.014
  %_11 = lshr i32 %3, 7
  %_0.i9 = add i32 %_11, %3
  %_0.i10 = mul i32 %_0.i9, 3
  br label %bb9

bb8:                                              ; preds = %bb2
  %_12 = lshr i32 %k.sroa.0.013, 3
  %4 = xor i32 %_12, %k.sroa.0.013
  br label %bb9

bb9:                                              ; preds = %bb8, %bb3
  %k.sroa.0.1 = phi i32 [ %_0.i10, %bb3 ], [ %4, %bb8 ]
  %5 = lshr i32 %x.sroa.0.014, 1
  %6 = icmp eq i32 %5, 0
  br i1 %6, label %bb10, label %bb2
}

; gaps::refused_branch_loop
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvCsa36UGBlHIuM_4gaps19refused_branch_loop(i32 noundef %0, i32 noundef %n) unnamed_addr #2 !guid !19 {
start:
  %_0.i.i.i13.not = icmp eq i32 %n, 0
  br i1 %_0.i.i.i13.not, label %bb6, label %bb5

bb5:                                              ; preds = %start, %bb13
  %spec.select17 = phi i32 [ %spec.select, %bb13 ], [ 1, %start ]
  %x.sroa.0.016 = phi i32 [ %x.sroa.0.1, %bb13 ], [ %0, %start ]
  %iter.sroa.0.015 = phi i32 [ %spec.select17, %bb13 ], [ 0, %start ]
  %_10 = and i32 %x.sroa.0.016, 1
  %.not = icmp eq i32 %_10, 0
  br i1 %.not, label %bb12, label %bb7

bb6:                                              ; preds = %bb13, %start
  %x.sroa.0.0.lcssa = phi i32 [ %0, %start ], [ %x.sroa.0.1, %bb13 ]
  ret i32 %x.sroa.0.0.lcssa

bb7:                                              ; preds = %bb5
  %_0.i11 = tail call noundef i32 @llvm.fshl.i32(i32 %x.sroa.0.016, i32 %x.sroa.0.016, i32 5)
  %_0.i10 = mul i32 %_0.i11, -1640531535
  %1 = xor i32 %_0.i10, %iter.sroa.0.015
  %_16 = lshr i32 %1, 7
  %_0.i8 = add i32 %_16, %1
  %_0.i9 = mul i32 %_0.i8, 3
  br label %bb13

bb12:                                             ; preds = %bb5
  %_17 = lshr i32 %x.sroa.0.016, 3
  %2 = xor i32 %_17, %x.sroa.0.016
  br label %bb13

bb13:                                             ; preds = %bb12, %bb7
  %x.sroa.0.1 = phi i32 [ %_0.i9, %bb7 ], [ %2, %bb12 ]
  %_0.i.i.i = icmp ult i32 %spec.select17, %n
  %_0.i1.i.i = zext i1 %_0.i.i.i to i32
  %spec.select = add nuw i32 %spec.select17, %_0.i1.i.i
  br i1 %_0.i.i.i, label %bb5, label %bb6
}

; gaps::nested
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvCsa36UGBlHIuM_4gaps6nested(i32 noundef %0, i32 noundef %y) unnamed_addr #2 !guid !20 {
start:
  %1 = icmp eq i32 %0, 0
  br i1 %1, label %bb7, label %bb3.preheader.lr.ph

bb3.preheader.lr.ph:                              ; preds = %start
  %2 = icmp eq i32 %y, 0
  br label %bb3.preheader

bb3.preheader:                                    ; preds = %bb3.preheader.lr.ph, %bb6
  %x.sroa.0.09 = phi i32 [ %0, %bb3.preheader.lr.ph ], [ %3, %bb6 ]
  %n.sroa.0.08 = phi i32 [ 0, %bb3.preheader.lr.ph ], [ %n.sroa.0.1.lcssa, %bb6 ]
  br i1 %2, label %bb6, label %bb4

bb7:                                              ; preds = %bb6, %start
  %n.sroa.0.0.lcssa = phi i32 [ 0, %start ], [ %n.sroa.0.1.lcssa, %bb6 ]
  ret i32 %n.sroa.0.0.lcssa

bb6:                                              ; preds = %bb4, %bb3.preheader
  %n.sroa.0.1.lcssa = phi i32 [ %n.sroa.0.08, %bb3.preheader ], [ %6, %bb4 ]
  %3 = lshr i32 %x.sroa.0.09, 8
  %4 = icmp eq i32 %3, 0
  br i1 %4, label %bb7, label %bb3.preheader

bb4:                                              ; preds = %bb3.preheader, %bb4
  %n.sroa.0.17 = phi i32 [ %6, %bb4 ], [ %n.sroa.0.08, %bb3.preheader ]
  %z.sroa.0.06 = phi i32 [ %7, %bb4 ], [ %y, %bb3.preheader ]
  %_0.i = mul i32 %n.sroa.0.17, 3
  %_8 = and i32 %z.sroa.0.06, 255
  %5 = xor i32 %_8, %_0.i
  %6 = xor i32 %5, %x.sroa.0.09
  %7 = lshr i32 %z.sroa.0.06, 8
  %8 = icmp eq i32 %7, 0
  br i1 %8, label %bb6, label %bb4
}

; gaps::ops_abs
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvCsa36UGBlHIuM_4gaps7ops_abs(i32 noundef %x, i8 noundef signext %y) unnamed_addr #0 !guid !21 {
start:
  %.not = icmp eq i32 %x, -2147483648
  %_0.sroa.4.0.i = tail call i32 @llvm.abs.i32(i32 %x, i1 true)
  %..i = select i1 %.not, i32 7, i32 %_0.sroa.4.0.i
  %_0.sroa.0.0.i1 = tail call noundef range(i8 0, -127) i8 @llvm.abs.i8(i8 %y, i1 false)
  %_0.i = sext i8 %_0.sroa.0.0.i1 to i32
  %_0 = xor i32 %..i, %_0.i
  ret i32 %_0
}

; gaps::ops_pow
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvCsa36UGBlHIuM_4gaps7ops_pow(i32 noundef %0, i32 noundef %1) unnamed_addr #2 !guid !22 {
start:
  %2 = icmp eq i32 %1, 0
  br i1 %2, label %bb8, label %bb2

bb8:                                              ; preds = %bb2, %start
  %r.sroa.0.0.lcssa = phi i32 [ 1, %start ], [ %r.sroa.0.1, %bb2 ]
  ret i32 %r.sroa.0.0.lcssa

bb2:                                              ; preds = %start, %bb2
  %b.sroa.0.010 = phi i32 [ %4, %bb2 ], [ %0, %start ]
  %e.sroa.0.09 = phi i32 [ %5, %bb2 ], [ %1, %start ]
  %r.sroa.0.08 = phi i32 [ %r.sroa.0.1, %bb2 ], [ 1, %start ]
  %_4 = and i32 %e.sroa.0.09, 1
  %.not = icmp eq i32 %_4, 0
  %_0.i7 = mul i32 %b.sroa.0.010, %r.sroa.0.08
  %_9 = lshr i32 %r.sroa.0.08, 3
  %3 = xor i32 %_0.i7, %_9
  %r.sroa.0.1 = select i1 %.not, i32 %r.sroa.0.08, i32 %3
  %_0.i = mul i32 %b.sroa.0.010, %b.sroa.0.010
  %4 = or i32 %_0.i, 1
  %5 = lshr i32 %e.sroa.0.09, 1
  %6 = icmp eq i32 %5, 0
  br i1 %6, label %bb8, label %bb2
}

; gaps::ops_rev
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvCsa36UGBlHIuM_4gaps7ops_rev(i32 noundef %x, i16 noundef zeroext %y, i8 noundef zeroext %z) unnamed_addr #0 !guid !23 {
start:
  %_0.i2 = tail call noundef i32 @llvm.bitreverse.i32(i32 %x)
  %_0.i1 = tail call noundef i16 @llvm.bitreverse.i16(i16 %y)
  %_0.i4 = zext i16 %_0.i1 to i32
  %_4 = xor i32 %_0.i2, %_0.i4
  %_0.i = tail call noundef i8 @llvm.bitreverse.i8(i8 %z)
  %_0.i3 = zext i8 %_0.i to i32
  %_8 = shl nuw nsw i32 %_0.i3, 8
  %_0 = xor i32 %_4, %_8
  ret i32 %_0
}

; gaps::ops_halve
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvCsa36UGBlHIuM_4gaps9ops_halve(i32 noundef %0, i32 noundef %d) unnamed_addr #2 !guid !24 {
start:
  %_44 = icmp ugt i32 %0, %d
  br i1 %_44, label %bb2, label %bb3

bb3.loopexit:                                     ; preds = %bb2
  %1 = shl i32 %4, 8
  %2 = xor i32 %3, %1
  br label %bb3

bb3:                                              ; preds = %bb3.loopexit, %start
  %x.sroa.0.0.lcssa = phi i32 [ %0, %start ], [ %2, %bb3.loopexit ]
  ret i32 %x.sroa.0.0.lcssa

bb2:                                              ; preds = %start, %bb2
  %x.sroa.0.06 = phi i32 [ %3, %bb2 ], [ %0, %start ]
  %n.sroa.0.05 = phi i32 [ %4, %bb2 ], [ 0, %start ]
  %3 = lshr i32 %x.sroa.0.06, 2
  %4 = add i32 %n.sroa.0.05, 1
  %_4 = icmp ugt i32 %3, %d
  br i1 %_4, label %bb2, label %bb3.loopexit
}

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i8 @llvm.fshl.i8(i8, i8, i8) #3

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.fshl.i32(i32, i32, i32) #3

; core::panicking::panic_const::panic_const_div_by_zero
; Function Attrs: cold noinline noreturn nounwind
declare dso_local void @_RNvNtNtCsfdHVUBLYipf_4core9panicking11panic_const23panic_const_div_by_zero(ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16)) unnamed_addr #4

; core::panicking::panic_fmt
; Function Attrs: cold noinline noreturn nounwind
declare dso_local void @_RNvNtCsfdHVUBLYipf_4core9panicking9panic_fmt(ptr noundef nonnull, ptr noundef nonnull, ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16)) unnamed_addr #4

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i8 @llvm.bitreverse.i8(i8) #3

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i16 @llvm.bitreverse.i16(i16) #3

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.bitreverse.i32(i32) #3

; Function Attrs: nocallback nofree nosync nounwind speculatable willreturn memory(none)
declare i8 @llvm.abs.i8(i8, i1 immarg) #5

; Function Attrs: nocallback nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.abs.i32(i32, i1 immarg) #5

attributes #0 = { mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #1 = { noinline nounwind "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #2 = { nofree noinline norecurse nosync nounwind memory(none) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #3 = { mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none) }
attributes #4 = { cold noinline noreturn nounwind "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #5 = { nocallback nofree nosync nounwind speculatable willreturn memory(none) }
attributes #6 = { noreturn nounwind }

!llvm.ident = !{!6}
!llvm.module.flags = !{!7}

!0 = !{i64 5991926294317398960}
!1 = !{i64 1089377261863779741}
!2 = !{i64 -7100192495475382330}
!3 = !{i64 -1763723875172467397}
!4 = !{i64 4867995763854149316}
!5 = !{i64 8845606133906486351}
!6 = !{!"rustc version 1.100.0 (0ef1bc386 2026-11-09)"}
!7 = !{i32 1, !"target-abi", !"ilp32"}
!8 = !{i64 -7544753105142471692}
!9 = !{i64 -418482964786465007}
!10 = !{i64 -1749917350549225076}
!11 = !{!"branch_weights", !"expected", i32 1, i32 2000}
!12 = !{i64 -738210250445404886}
!13 = !{i64 4813825109687063385}
!14 = !{i64 -1354618803248096055}
!15 = !{i64 -1151418809157627134}
!16 = !{i64 -3655773543566700569}
!17 = !{i64 3368875446258461641}
!18 = !{i64 8271841390399562301}
!19 = !{i64 -7909493201131185038}
!20 = !{i64 8648242904288241377}
!21 = !{i64 2518423910218208687}
!22 = !{i64 6929764771856359631}
!23 = !{i64 4976211241482955087}
!24 = !{i64 6049642946408425807}
