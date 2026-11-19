; GENERATED from crates/recant-lift-suite/src/lib.rs by crates/recant-lift (recant-ir32); do not edit
; ModuleID = 'suite.e5480089d88879b-cgu.0'
source_filename = "suite.e5480089d88879b-cgu.0"
target datalayout = "e-m:e-p:32:32-i64:64-n32-S128"
target triple = "riscv32"

@alloc_81026f6bb2e1c4188098bb2fe428da14 = private unnamed_addr constant [38 x i8] c"crates/recant-lift-suite/src/arith.rs\00", align 1, !guid !0
@alloc_f30b196a48923d2572cfbe7b31f89498 = private unnamed_addr constant <{ ptr, [12 x i8] }> <{ ptr @alloc_81026f6bb2e1c4188098bb2fe428da14, [12 x i8] c"%\00\00\00/\01\00\00\14\00\00\00" }>, align 4, !guid !1

; suite::bits::gray_decode
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4bits11gray_decode(i32 noundef %g) unnamed_addr #0 !guid !4 {
start:
  %_3 = lshr i32 %g, 1
  %b = xor i32 %_3, %g
  %_5 = lshr i32 %b, 2
  %b1 = xor i32 %_5, %b
  %_7 = lshr i32 %b1, 4
  %b2 = xor i32 %_7, %b1
  %_9 = lshr i32 %b2, 8
  %b3 = xor i32 %_9, %b2
  %_10 = lshr i32 %b3, 16
  %_0 = xor i32 %_10, %b3
  ret i32 %_0
}

; suite::bits::gray_encode
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4bits11gray_encode(i32 noundef %b) unnamed_addr #0 !guid !5 {
start:
  %_2 = lshr i32 %b, 1
  %_0 = xor i32 %_2, %b
  ret i32 %_0
}

; suite::bits::nlz
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 0, 33) i32 @_RNvNtCs1ehhdq5GgEF_5suite4bits3nlz(i32 noundef %x) unnamed_addr #0 !guid !6 {
start:
  %0 = icmp eq i32 %x, 0
  br i1 %0, label %_RNvNtCs1ehhdq5GgEF_5suite4bits10nlz_search.exit, label %bb2.i

bb2.i:                                            ; preds = %start
  %1 = icmp ult i32 %x, 65536
  %2 = shl nuw i32 %x, 16
  %spec.select.i = select i1 %1, i32 17, i32 1
  %spec.select14.i = select i1 %1, i32 %2, i32 %x
  %3 = icmp ult i32 %spec.select14.i, 16777216
  %4 = or disjoint i32 %spec.select.i, 8
  %5 = shl nuw i32 %spec.select14.i, 8
  %n.sroa.0.1.i = select i1 %3, i32 %4, i32 %spec.select.i
  %x.sroa.0.1.i = select i1 %3, i32 %5, i32 %spec.select14.i
  %6 = icmp ult i32 %x.sroa.0.1.i, 268435456
  %7 = or disjoint i32 %n.sroa.0.1.i, 4
  %8 = shl nuw i32 %x.sroa.0.1.i, 4
  %n.sroa.0.2.i = select i1 %6, i32 %7, i32 %n.sroa.0.1.i
  %x.sroa.0.2.i = select i1 %6, i32 %8, i32 %x.sroa.0.1.i
  %9 = icmp ult i32 %x.sroa.0.2.i, 1073741824
  %10 = or disjoint i32 %n.sroa.0.2.i, 2
  %11 = shl nuw i32 %x.sroa.0.2.i, 2
  %n.sroa.0.3.i = select i1 %9, i32 %10, i32 %n.sroa.0.2.i
  %x.sroa.0.3.i = select i1 %9, i32 %11, i32 %x.sroa.0.2.i
  %_12.neg.i = ashr i32 %x.sroa.0.3.i, 31
  %12 = add nsw i32 %_12.neg.i, %n.sroa.0.3.i
  br label %_RNvNtCs1ehhdq5GgEF_5suite4bits10nlz_search.exit

_RNvNtCs1ehhdq5GgEF_5suite4bits10nlz_search.exit: ; preds = %start, %bb2.i
  %_0.sroa.0.0.i = phi i32 [ %12, %bb2.i ], [ 32, %start ]
  ret i32 %_0.sroa.0.0.i
}

; suite::bits::ntz
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 0, 33) i32 @_RNvNtCs1ehhdq5GgEF_5suite4bits3ntz(i32 noundef %0) unnamed_addr #0 !guid !7 {
start:
  %1 = icmp eq i32 %0, 0
  br i1 %1, label %bb15, label %bb2

bb2:                                              ; preds = %start
  %_4 = and i32 %0, 65535
  %2 = icmp eq i32 %_4, 0
  %3 = lshr exact i32 %0, 16
  %spec.select = select i1 %2, i32 17, i32 1
  %spec.select14 = select i1 %2, i32 %3, i32 %0
  %_6 = and i32 %spec.select14, 255
  %4 = icmp eq i32 %_6, 0
  %5 = or disjoint i32 %spec.select, 8
  %6 = lshr exact i32 %spec.select14, 8
  %n.sroa.0.1 = select i1 %4, i32 %5, i32 %spec.select
  %x.sroa.0.1 = select i1 %4, i32 %6, i32 %spec.select14
  %_8 = and i32 %x.sroa.0.1, 15
  %7 = icmp eq i32 %_8, 0
  %8 = or disjoint i32 %n.sroa.0.1, 4
  %9 = lshr exact i32 %x.sroa.0.1, 4
  %n.sroa.0.2 = select i1 %7, i32 %8, i32 %n.sroa.0.1
  %x.sroa.0.2 = select i1 %7, i32 %9, i32 %x.sroa.0.1
  %_10 = and i32 %x.sroa.0.2, 3
  %10 = icmp eq i32 %_10, 0
  %11 = or disjoint i32 %n.sroa.0.2, 2
  %12 = lshr exact i32 %x.sroa.0.2, 2
  %n.sroa.0.3 = select i1 %10, i32 %11, i32 %n.sroa.0.2
  %x.sroa.0.3 = select i1 %10, i32 %12, i32 %x.sroa.0.2
  %_12 = and i32 %x.sroa.0.3, 1
  %13 = sub nuw nsw i32 %n.sroa.0.3, %_12
  br label %bb15

bb15:                                             ; preds = %start, %bb2
  %_0.sroa.0.0 = phi i32 [ %13, %bb2 ], [ 32, %start ]
  ret i32 %_0.sroa.0.0
}

; suite::bits::pop
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 0, 64) i32 @_RNvNtCs1ehhdq5GgEF_5suite4bits3pop(i32 noundef %x) unnamed_addr #0 !guid !8 {
start:
  %_4 = lshr i32 %x, 1
  %_3 = and i32 %_4, 1431655765
  %x1 = sub i32 %x, %_3
  %_6 = and i32 %x1, 858993459
  %_8 = lshr i32 %x1, 2
  %_7 = and i32 %_8, 858993459
  %x2 = add nuw nsw i32 %_7, %_6
  %_11 = lshr i32 %x2, 4
  %_10 = add nuw nsw i32 %_11, %x2
  %x3 = and i32 %_10, 252645135
  %_13 = lshr i32 %x3, 8
  %x4 = add nuw nsw i32 %_13, %x3
  %_15 = lshr i32 %x4, 16
  %x5 = add nuw nsw i32 %_15, %x4
  %_0 = and i32 %x5, 63
  ret i32 %_0
}

; suite::bits::rev
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4bits3rev(i32 noundef %x) unnamed_addr #0 !guid !9 {
start:
  %_0 = tail call i32 @llvm.bitreverse.i32(i32 %x)
  ret i32 %_0
}

; suite::bits::clp2
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4bits4clp2(i32 noundef %x) unnamed_addr #0 !guid !10 {
start:
  %_0.i7 = add i32 %x, -1
  %_4 = lshr i32 %_0.i7, 1
  %x2 = or i32 %_4, %_0.i7
  %_6 = lshr i32 %x2, 2
  %x3 = or i32 %_6, %x2
  %_8 = lshr i32 %x3, 4
  %x4 = or i32 %_8, %x3
  %_10 = lshr i32 %x4, 8
  %x5 = or i32 %_10, %x4
  %_12 = lshr i32 %x5, 16
  %x6 = or i32 %_12, %x5
  %_0.i = add i32 %x6, 1
  ret i32 %_0.i
}

; suite::bits::flp2
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4bits4flp2(i32 noundef %x) unnamed_addr #0 !guid !11 {
start:
  %_3 = lshr i32 %x, 1
  %x1 = or i32 %_3, %x
  %_5 = lshr i32 %x1, 2
  %x2 = or i32 %_5, %x1
  %_7 = lshr i32 %x2, 4
  %x3 = or i32 %_7, %x2
  %_9 = lshr i32 %x3, 8
  %x4 = or i32 %_9, %x3
  %_11 = lshr i32 %x4, 16
  %x5 = or i32 %_11, %x4
  %_12 = lshr i32 %x5, 1
  %_0 = sub i32 %x5, %_12
  ret i32 %_0
}

; suite::bits::ilog2
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 -1, 32) i32 @_RNvNtCs1ehhdq5GgEF_5suite4bits5ilog2(i32 noundef %x) unnamed_addr #0 !guid !12 {
start:
  %0 = icmp eq i32 %x, 0
  br i1 %0, label %_RNvNtCs1ehhdq5GgEF_5suite4bits10nlz_search.exit, label %bb2.i

bb2.i:                                            ; preds = %start
  %1 = icmp ult i32 %x, 65536
  %2 = shl nuw i32 %x, 16
  %spec.select.i = select i1 %1, i32 17, i32 1
  %spec.select14.i = select i1 %1, i32 %2, i32 %x
  %3 = icmp ult i32 %spec.select14.i, 16777216
  %4 = or disjoint i32 %spec.select.i, 8
  %5 = shl nuw i32 %spec.select14.i, 8
  %n.sroa.0.1.i = select i1 %3, i32 %4, i32 %spec.select.i
  %x.sroa.0.1.i = select i1 %3, i32 %5, i32 %spec.select14.i
  %6 = icmp ult i32 %x.sroa.0.1.i, 268435456
  %7 = or disjoint i32 %n.sroa.0.1.i, 4
  %8 = shl nuw i32 %x.sroa.0.1.i, 4
  %n.sroa.0.2.i = select i1 %6, i32 %7, i32 %n.sroa.0.1.i
  %x.sroa.0.2.i = select i1 %6, i32 %8, i32 %x.sroa.0.1.i
  %9 = icmp ult i32 %x.sroa.0.2.i, 1073741824
  %10 = or disjoint i32 %n.sroa.0.2.i, 2
  %11 = shl nuw i32 %x.sroa.0.2.i, 2
  %n.sroa.0.3.i = select i1 %9, i32 %10, i32 %n.sroa.0.2.i
  %x.sroa.0.3.i = select i1 %9, i32 %11, i32 %x.sroa.0.2.i
  %_12.neg.i.neg2 = lshr i32 %x.sroa.0.3.i, 31
  %reass.sub = sub nsw i32 %_12.neg.i.neg2, %n.sroa.0.3.i
  %12 = add nsw i32 %reass.sub, 31
  br label %_RNvNtCs1ehhdq5GgEF_5suite4bits10nlz_search.exit

_RNvNtCs1ehhdq5GgEF_5suite4bits10nlz_search.exit: ; preds = %start, %bb2.i
  %_0.sroa.0.0.i = phi i32 [ %12, %bb2.i ], [ -1, %start ]
  ret i32 %_0.sroa.0.0.i
}

; suite::bits::morton
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4bits6morton(i16 noundef zeroext %x, i16 noundef zeroext %y) unnamed_addr #0 !guid !13 {
start:
  %_0.i.i = zext i16 %x to i32
  %_5.i = shl nuw nsw i32 %_0.i.i, 8
  %_4.i = or i32 %_5.i, %_0.i.i
  %x2.i = and i32 %_4.i, 16711935
  %_8.i = shl nuw nsw i32 %x2.i, 4
  %_7.i = or i32 %_8.i, %x2.i
  %x3.i = and i32 %_7.i, 252645135
  %_11.i = shl nuw nsw i32 %x3.i, 2
  %_10.i = or i32 %_11.i, %x3.i
  %x4.i = and i32 %_10.i, 858993459
  %_13.i = shl nuw nsw i32 %x4.i, 1
  %_12.i = or i32 %_13.i, %x4.i
  %_0.i = and i32 %_12.i, 1431655765
  %_0.i.i1 = zext i16 %y to i32
  %_5.i2 = shl nuw nsw i32 %_0.i.i1, 8
  %_4.i3 = or i32 %_5.i2, %_0.i.i1
  %x2.i4 = and i32 %_4.i3, 16711935
  %_8.i5 = shl nuw nsw i32 %x2.i4, 4
  %_7.i6 = or i32 %_8.i5, %x2.i4
  %x3.i7 = and i32 %_7.i6, 252645135
  %_11.i8 = shl nuw nsw i32 %x3.i7, 2
  %_10.i9 = or i32 %_11.i8, %x3.i7
  %x4.i10 = and i32 %_10.i9, 858993459
  %0 = shl nuw i32 %x4.i10, 2
  %1 = shl nuw nsw i32 %x4.i10, 1
  %_0.i13 = or i32 %0, %1
  %_4 = and i32 %_0.i13, -1431655766
  %_0 = or disjoint i32 %_4, %_0.i
  ret i32 %_0
}

; suite::bits::parity
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 0, 2) i32 @_RNvNtCs1ehhdq5GgEF_5suite4bits6parity(i32 noundef %x) unnamed_addr #0 !guid !14 {
start:
  %_3 = lshr i32 %x, 1
  %y = xor i32 %_3, %x
  %_5 = lshr i32 %y, 2
  %y1 = xor i32 %_5, %y
  %_7 = lshr i32 %y1, 4
  %y2 = xor i32 %_7, %y1
  %_9 = lshr i32 %y2, 8
  %y3 = xor i32 %_9, %y2
  %_11 = lshr i32 %y3, 16
  %y4 = xor i32 %_11, %y3
  %_0 = and i32 %y4, 1
  ret i32 %_0
}

; suite::bits::hasless
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 0, 2) i32 @_RNvNtCs1ehhdq5GgEF_5suite4bits7hasless(i32 noundef %x, i8 noundef zeroext %n) unnamed_addr #0 !guid !15 {
start:
  %_0.i2 = zext i8 %n to i32
  %_7.neg = mul i32 %_0.i2, -16843009
  %_0.i = add i32 %_7.neg, %x
  %_9 = and i32 %x, -2139062144
  %_5 = xor i32 %_9, -2139062144
  %_4 = and i32 %_5, %_0.i
  %_3 = icmp ne i32 %_4, 0
  %_0.i1 = zext i1 %_3 to i32
  ret i32 %_0.i1
}

; suite::bits::haszero
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 0, -2139062143) i32 @_RNvNtCs1ehhdq5GgEF_5suite4bits7haszero(i32 noundef %v) unnamed_addr #0 !guid !16 {
start:
  %_0.i = add i32 %v, -16843009
  %_4 = and i32 %v, -2139062144
  %_2 = xor i32 %_4, -2139062144
  %_0 = and i32 %_2, %_0.i
  ret i32 %_0
}

; suite::bits::shuffle
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4bits7shuffle(i32 noundef %0) unnamed_addr #0 !guid !17 {
start:
  %_5 = lshr i32 %0, 8
  %_3 = xor i32 %_5, %0
  %1 = and i32 %_3, 65280
  %2 = mul nuw nsw i32 %1, 257
  %3 = xor i32 %2, %0
  %_12 = lshr i32 %3, 4
  %_10 = xor i32 %_12, %3
  %4 = and i32 %_10, 15728880
  %5 = mul nuw nsw i32 %4, 17
  %6 = xor i32 %5, %3
  %_19 = lshr i32 %6, 2
  %_17 = xor i32 %_19, %6
  %7 = and i32 %_17, 202116108
  %8 = mul nuw nsw i32 %7, 5
  %9 = xor i32 %8, %6
  %_26 = lshr i32 %9, 1
  %_24 = xor i32 %_26, %9
  %10 = and i32 %_24, 572662306
  %11 = mul nuw nsw i32 %10, 3
  %_0 = xor i32 %11, %9
  ret i32 %_0
}

; suite::bits::hasvalue
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 0, 2) i32 @_RNvNtCs1ehhdq5GgEF_5suite4bits8hasvalue(i32 noundef %x, i8 noundef zeroext %n) unnamed_addr #0 !guid !18 {
start:
  %_0.i2 = zext i8 %n to i32
  %_4 = mul nuw i32 %_0.i2, 16843009
  %v = xor i32 %_4, %x
  %0 = sub i32 16843008, %v
  %1 = or i32 %0, %v
  %2 = and i32 %1, -2139062144
  %_6 = icmp ne i32 %2, -2139062144
  %_0.i1 = zext i1 %_6 to i32
  ret i32 %_0.i1
}

; suite::bits::unshuffle
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4bits9unshuffle(i32 noundef %0) unnamed_addr #0 !guid !19 {
start:
  %_5 = lshr i32 %0, 1
  %_3 = xor i32 %_5, %0
  %1 = and i32 %_3, 572662306
  %2 = mul nuw nsw i32 %1, 3
  %3 = xor i32 %2, %0
  %_12 = lshr i32 %3, 2
  %_10 = xor i32 %_12, %3
  %4 = and i32 %_10, 202116108
  %5 = mul nuw nsw i32 %4, 5
  %6 = xor i32 %5, %3
  %_19 = lshr i32 %6, 4
  %_17 = xor i32 %_19, %6
  %7 = and i32 %_17, 15728880
  %8 = mul nuw nsw i32 %7, 17
  %9 = xor i32 %8, %6
  %_26 = lshr i32 %9, 8
  %_24 = xor i32 %_26, %9
  %10 = and i32 %_24, 65280
  %11 = mul nuw nsw i32 %10, 257
  %_0 = xor i32 %11, %9
  ret i32 %_0
}

; suite::hash::fnv1a_byte
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4hash10fnv1a_byte(i32 noundef %h, i8 noundef zeroext %byte) unnamed_addr #0 !guid !20 {
start:
  %_0.i1 = zext i8 %byte to i32
  %_3 = xor i32 %h, %_0.i1
  %_0.i = mul i32 %_3, 16777619
  ret i32 %_0.i
}

; suite::hash::oaat_final
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4hash10oaat_final(i32 noundef %h) unnamed_addr #0 !guid !21 {
start:
  %_0.i3 = mul i32 %h, 9
  %_5 = lshr i32 %_0.i3, 11
  %h2 = xor i32 %_5, %_0.i3
  %_0.i = mul i32 %h2, 32769
  ret i32 %_0.i
}

; suite::hash::triple32_r
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4hash10triple32_r(i32 noundef %x) unnamed_addr #0 !guid !22 {
start:
  %_4 = lshr i32 %x, 14
  %_5 = lshr i32 %x, 28
  %0 = xor i32 %_5, %_4
  %x1 = xor i32 %0, %x
  %_0.i8 = mul i32 %x1, 850532099
  %_9 = lshr i32 %_0.i8, 15
  %_10 = lshr i32 %_0.i8, 30
  %1 = xor i32 %_10, %_9
  %x3 = xor i32 %1, %_0.i8
  %_0.i7 = mul i32 %x3, 1184763313
  %_14 = lshr i32 %_0.i7, 11
  %_15 = lshr i32 %_0.i7, 22
  %2 = xor i32 %_15, %_14
  %x5 = xor i32 %2, %_0.i7
  %_0.i = mul i32 %x5, 2041073779
  %_17 = lshr i32 %_0.i, 17
  %_0 = xor i32 %_17, %_0.i
  ret i32 %_0
}

; suite::hash::xorshift32
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4hash10xorshift32(i32 noundef %y) unnamed_addr #0 !guid !23 {
start:
  %_3 = shl i32 %y, 13
  %y1 = xor i32 %_3, %y
  %_5 = lshr i32 %y1, 17
  %y2 = xor i32 %_5, %y1
  %_6 = shl i32 %y2, 5
  %_0 = xor i32 %_6, %y2
  ret i32 %_0
}

; suite::hash::lowbias32_r
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4hash11lowbias32_r(i32 noundef %x) unnamed_addr #0 !guid !24 {
start:
  %_3 = lshr i32 %x, 16
  %x1 = xor i32 %_3, %x
  %_0.i5 = mul i32 %x1, 1124208931
  %_7 = lshr i32 %_0.i5, 15
  %_8 = lshr i32 %_0.i5, 30
  %0 = xor i32 %_8, %_7
  %x3 = xor i32 %0, %_0.i5
  %_0.i = mul i32 %x3, 493478565
  %_10 = lshr i32 %_0.i, 16
  %_0 = xor i32 %_10, %_0.i
  ret i32 %_0
}

; suite::hash::murmur3_word
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4hash12murmur3_word(i32 noundef %key, i32 noundef %seed) unnamed_addr #0 !guid !25 {
start:
  %_0.i7 = mul i32 %key, -862048943
  %_0.i8 = tail call noundef i32 @llvm.fshl.i32(i32 %_0.i7, i32 %_0.i7, i32 15)
  %_0.i6 = mul i32 %_0.i8, 461845907
  %_7 = xor i32 %_0.i6, %seed
  %_0.i9 = tail call noundef i32 @llvm.fshl.i32(i32 %_7, i32 %_7, i32 13)
  %_0.i5 = mul i32 %_0.i9, 5
  %_0.i4 = add i32 %_0.i5, -430675100
  %_3.i = lshr i32 %_0.i4, 16
  %0 = xor i32 %_0.i4, %_3.i
  %h1.i = xor i32 %0, 4
  %_0.i5.i = mul i32 %h1.i, -2048144789
  %_6.i = lshr i32 %_0.i5.i, 13
  %h3.i = xor i32 %_6.i, %_0.i5.i
  %_0.i.i = mul i32 %h3.i, -1028477387
  %_8.i = lshr i32 %_0.i.i, 16
  %_0.i = xor i32 %_8.i, %_0.i.i
  ret i32 %_0.i
}

; suite::hash::pcg_rxs_m_xs
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4hash12pcg_rxs_m_xs(i32 noundef %state) unnamed_addr #0 !guid !26 {
start:
  %_6.i = lshr i32 %state, 28
  %_5.i = add nuw nsw i32 %_6.i, 4
  %_4.i = lshr i32 %state, %_5.i
  %_3.i = xor i32 %_4.i, %state
  %_0.i.i = mul i32 %_3.i, 277803737
  %_7.i = lshr i32 %_0.i.i, 22
  %_0.i = xor i32 %_7.i, %_0.i.i
  ret i32 %_0.i
}

; suite::hash::fmix32
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4hash6fmix32(i32 noundef %h) unnamed_addr #0 !guid !27 {
start:
  %_3.i = lshr i32 %h, 16
  %h1.i = xor i32 %_3.i, %h
  %_0.i5.i = mul i32 %h1.i, -2048144789
  %_6.i = lshr i32 %_0.i5.i, 13
  %h3.i = xor i32 %_6.i, %_0.i5.i
  %_0.i.i = mul i32 %h3.i, -1028477387
  %_8.i = lshr i32 %_0.i.i, 16
  %_0.i = xor i32 %_8.i, %_0.i.i
  ret i32 %_0.i
}

; suite::hash::pcg_hash
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4hash8pcg_hash(i32 noundef %v) unnamed_addr #0 !guid !28 {
start:
  %_0.i1.i = mul i32 %v, 747796405
  %_0.i.i = add i32 %_0.i1.i, -1403630843
  %_6.i = lshr i32 %_0.i.i, 28
  %_5.i = add nuw nsw i32 %_6.i, 4
  %_4.i = lshr i32 %_0.i.i, %_5.i
  %_3.i = xor i32 %_4.i, %_0.i.i
  %_0.i.i1 = mul i32 %_3.i, 277803737
  %_7.i = lshr i32 %_0.i.i1, 22
  %_0.i = xor i32 %_7.i, %_0.i.i1
  ret i32 %_0.i
}

; suite::hash::pcg_step
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4hash8pcg_step(i32 noundef %state) unnamed_addr #0 !guid !29 {
start:
  %_0.i1.i = mul i32 %state, 747796405
  %_0.i.i = add i32 %_0.i1.i, -1403630843
  ret i32 %_0.i.i
}

; suite::hash::triple32
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4hash8triple32(i32 noundef %x) unnamed_addr #0 !guid !30 {
start:
  %_3 = lshr i32 %x, 17
  %x1 = xor i32 %_3, %x
  %_0.i8 = mul i32 %x1, -312814405
  %_6 = lshr i32 %_0.i8, 11
  %x3 = xor i32 %_6, %_0.i8
  %_0.i7 = mul i32 %x3, -1404298415
  %_9 = lshr i32 %_0.i7, 15
  %x5 = xor i32 %_9, %_0.i7
  %_0.i = mul i32 %x5, 830770091
  %_11 = lshr i32 %_0.i, 14
  %_0 = xor i32 %_11, %_0.i
  ret i32 %_0
}

; suite::hash::lowbias32
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4hash9lowbias32(i32 noundef %x) unnamed_addr #0 !guid !31 {
start:
  %_3 = lshr i32 %x, 16
  %x1 = xor i32 %_3, %x
  %_0.i5 = mul i32 %x1, 2146121005
  %_6 = lshr i32 %_0.i5, 15
  %x3 = xor i32 %_6, %_0.i5
  %_0.i = mul i32 %x3, -2073254261
  %_8 = lshr i32 %_0.i, 16
  %_0 = xor i32 %_8, %_0.i
  ret i32 %_0
}

; suite::hash::oaat_byte
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite4hash9oaat_byte(i32 noundef %h, i8 noundef zeroext %byte) unnamed_addr #0 !guid !32 {
start:
  %_0.i4 = zext i8 %byte to i32
  %_0.i3 = add i32 %h, %_0.i4
  %_0.i = mul i32 %_0.i3, 1025
  %_7 = lshr i32 %_0.i, 6
  %_0 = xor i32 %_7, %_0.i
  ret i32 %_0
}

; suite::arith::fix16_sadd
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite5arith10fix16_sadd(i32 noundef %a, i32 noundef %b) unnamed_addr #0 !guid !33 {
start:
  %_0.i = add i32 %b, %a
  %_7 = xor i32 %b, %a
  %0 = icmp sgt i32 %_7, -1
  %_9 = xor i32 %_0.i, %a
  %1 = icmp slt i32 %_9, 0
  %or.cond.not4 = and i1 %0, %1
  %_10 = icmp eq i32 %_0.i, -2147483648
  %or.cond2 = or i1 %_10, %or.cond.not4
  %_12 = icmp sgt i32 %a, 0
  %. = select i1 %_12, i32 2147483647, i32 -2147483648
  %r.sroa.0.0 = select i1 %or.cond2, i32 %., i32 %_0.i
  ret i32 %r.sroa.0.0
}

; suite::arith::gcd_euclid
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite5arith10gcd_euclid(i32 noundef %0, i32 noundef %1) unnamed_addr #1 !guid !34 {
start:
  %2 = icmp eq i32 %1, 0
  br i1 %2, label %bb4, label %bb3

bb4:                                              ; preds = %bb3, %start
  %u.sroa.0.0.lcssa = phi i32 [ %0, %start ], [ %v.sroa.0.05, %bb3 ]
  ret i32 %u.sroa.0.0.lcssa

bb3:                                              ; preds = %start, %bb3
  %u.sroa.0.06 = phi i32 [ %v.sroa.0.05, %bb3 ], [ %0, %start ]
  %v.sroa.0.05 = phi i32 [ %_5, %bb3 ], [ %1, %start ]
  %_5 = urem i32 %u.sroa.0.06, %v.sroa.0.05
  %3 = icmp eq i32 %_5, 0
  br i1 %3, label %bb4, label %bb3
}

; suite::arith::isqrt_newton
; Function Attrs: noinline nounwind
define dso_local noundef range(i32 0, 65537) i32 @_RNvNtCs1ehhdq5GgEF_5suite5arith12isqrt_newton(i32 noundef %x) unnamed_addr #2 !guid !35 {
start:
  %_2 = icmp ult i32 %x, 2
  br i1 %_2, label %bb19, label %bb2

bb2:                                              ; preds = %start
  %0 = add i32 %x, -1
  %_5 = icmp ugt i32 %0, 65535
  %1 = lshr i32 %0, 16
  %spec.select = select i1 %_5, i32 %1, i32 %0
  %spec.select17 = select i1 %_5, i32 9, i32 1
  %_7 = icmp samesign ugt i32 %spec.select, 255
  %2 = or disjoint i32 %spec.select17, 4
  %3 = lshr i32 %spec.select, 8
  %x1.sroa.0.1 = select i1 %_7, i32 %3, i32 %spec.select
  %s.sroa.0.1 = select i1 %_7, i32 %2, i32 %spec.select17
  %_9 = icmp samesign ugt i32 %x1.sroa.0.1, 15
  %4 = or disjoint i32 %s.sroa.0.1, 2
  %5 = lshr i32 %x1.sroa.0.1, 4
  %x1.sroa.0.2 = select i1 %_9, i32 %5, i32 %x1.sroa.0.1
  %s.sroa.0.2 = select i1 %_9, i32 %4, i32 %s.sroa.0.1
  %_11 = icmp samesign ugt i32 %x1.sroa.0.2, 3
  %6 = zext i1 %_11 to i32
  %s.sroa.0.3 = add nuw nsw i32 %s.sroa.0.2, %6
  %7 = shl nuw nsw i32 1, %s.sroa.0.3
  %_16 = lshr i32 %x, %s.sroa.0.3
  %_14 = add nuw i32 %7, %_16
  %g1.sroa.0.019 = lshr i32 %_14, 1
  %_1720 = icmp samesign ult i32 %g1.sroa.0.019, %7
  br i1 %_1720, label %bb16, label %bb19

bb16:                                             ; preds = %bb2, %bb17
  %g1.sroa.0.021 = phi i32 [ %g1.sroa.0.0, %bb17 ], [ %g1.sroa.0.019, %bb2 ]
  %_24 = icmp eq i32 %g1.sroa.0.021, 0
  br i1 %_24, label %panic, label %bb17

bb19:                                             ; preds = %bb17, %bb2, %start
  %g0.sroa.0.1 = phi i32 [ %x, %start ], [ %7, %bb2 ], [ %g1.sroa.0.021, %bb17 ]
  ret i32 %g0.sroa.0.1

bb17:                                             ; preds = %bb16
  %_22 = udiv i32 %x, %g1.sroa.0.021
  %_20 = add i32 %_22, %g1.sroa.0.021
  %g1.sroa.0.0 = lshr i32 %_20, 1
  %_17 = icmp samesign ult i32 %g1.sroa.0.0, %g1.sroa.0.021
  br i1 %_17, label %bb16, label %bb19

panic:                                            ; preds = %bb16
; call core::panicking::panic_const::panic_const_div_by_zero
  tail call void @_RNvNtNtCsfdHVUBLYipf_4core9panicking11panic_const23panic_const_div_by_zero(ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16) @alloc_f30b196a48923d2572cfbe7b31f89498) #8
  unreachable
}

; suite::arith::collatz_steps
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite5arith13collatz_steps(i32 noundef %0, i32 noundef %bound) unnamed_addr #1 !guid !36 {
start:
  %_37 = icmp ugt i32 %0, 1
  %_58 = icmp ne i32 %bound, 0
  %or.cond9 = and i1 %_37, %_58
  br i1 %or.cond9, label %bb3, label %bb11

bb11:                                             ; preds = %bb3, %start
  %s.sroa.0.0.lcssa = phi i32 [ 0, %start ], [ %3, %bb3 ]
  ret i32 %s.sroa.0.0.lcssa

bb3:                                              ; preds = %start, %bb3
  %n.sroa.0.011 = phi i32 [ %_7.sroa.0.0, %bb3 ], [ %0, %start ]
  %s.sroa.0.010 = phi i32 [ %3, %bb3 ], [ 0, %start ]
  %_8 = and i32 %n.sroa.0.011, 1
  %1 = icmp eq i32 %_8, 0
  %2 = lshr exact i32 %n.sroa.0.011, 1
  %_0.i6 = mul i32 %n.sroa.0.011, 3
  %_0.i = add i32 %_0.i6, 1
  %_7.sroa.0.0 = select i1 %1, i32 %2, i32 %_0.i
  %3 = add nuw i32 %s.sroa.0.010, 1
  %_3 = icmp ugt i32 %_7.sroa.0.0, 1
  %_5 = icmp ult i32 %3, %bound
  %or.cond = select i1 %_3, i1 %_5, i1 false
  br i1 %or.cond, label %bb3, label %bb11
}

; suite::arith::abs
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 0, -2147483647) i32 @_RNvNtCs1ehhdq5GgEF_5suite5arith3abs(i32 noundef %x) unnamed_addr #0 !guid !37 {
start:
  %_0.i = tail call i32 @llvm.abs.i32(i32 %x, i1 false)
  ret i32 %_0.i
}

; suite::arith::gcd
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite5arith3gcd(i32 noundef %0, i32 noundef %1) unnamed_addr #1 !guid !38 {
start:
  %2 = icmp eq i32 %0, 0
  br i1 %2, label %bb19, label %bb2

bb2:                                              ; preds = %start
  %3 = icmp eq i32 %1, 0
  br i1 %3, label %bb19, label %bb5.preheader

bb5.preheader:                                    ; preds = %bb2
  %_723 = or i32 %0, %1
  %_624 = and i32 %_723, 1
  %4 = icmp eq i32 %_624, 0
  br i1 %4, label %bb6, label %bb8.preheader

bb19:                                             ; preds = %bb2, %start, %bb17
  %_0.sroa.0.0 = phi i32 [ %16, %bb17 ], [ %1, %start ], [ %0, %bb2 ]
  ret i32 %_0.sroa.0.0

bb8.preheader.loopexit:                           ; preds = %bb6
  %5 = and i32 %8, 31
  br label %bb8.preheader

bb8.preheader:                                    ; preds = %bb8.preheader.loopexit, %bb5.preheader
  %shift.sroa.0.0.lcssa = phi i32 [ 0, %bb5.preheader ], [ %5, %bb8.preheader.loopexit ]
  %v.sroa.0.0.lcssa = phi i32 [ %1, %bb5.preheader ], [ %7, %bb8.preheader.loopexit ]
  %u.sroa.0.0.lcssa = phi i32 [ %0, %bb5.preheader ], [ %6, %bb8.preheader.loopexit ]
  br label %bb8

bb6:                                              ; preds = %bb5.preheader, %bb6
  %u.sroa.0.027 = phi i32 [ %6, %bb6 ], [ %0, %bb5.preheader ]
  %v.sroa.0.026 = phi i32 [ %7, %bb6 ], [ %1, %bb5.preheader ]
  %shift.sroa.0.025 = phi i32 [ %8, %bb6 ], [ 0, %bb5.preheader ]
  %6 = lshr i32 %u.sroa.0.027, 1
  %7 = lshr i32 %v.sroa.0.026, 1
  %8 = add i32 %shift.sroa.0.025, 1
  %_7 = or i32 %6, %7
  %_6 = and i32 %_7, 1
  %9 = icmp eq i32 %_6, 0
  br i1 %9, label %bb6, label %bb8.preheader.loopexit

bb8:                                              ; preds = %bb8, %bb8.preheader
  %u.sroa.0.1 = phi i32 [ %11, %bb8 ], [ %u.sroa.0.0.lcssa, %bb8.preheader ]
  %_10 = and i32 %u.sroa.0.1, 1
  %10 = icmp eq i32 %_10, 0
  %11 = lshr exact i32 %u.sroa.0.1, 1
  br i1 %10, label %bb8, label %bb11.outer

bb11:                                             ; preds = %bb11, %bb11.outer
  %v.sroa.0.1 = phi i32 [ %13, %bb11 ], [ %v.sroa.0.1.ph, %bb11.outer ]
  %_12 = and i32 %v.sroa.0.1, 1
  %12 = icmp eq i32 %_12, 0
  %13 = lshr exact i32 %v.sroa.0.1, 1
  br i1 %12, label %bb11, label %bb13

bb13:                                             ; preds = %bb11
  %spec.select = tail call i32 @llvm.umax.i32(i32 %u.sroa.0.2.ph, i32 %v.sroa.0.1)
  %spec.select22 = tail call i32 @llvm.umin.i32(i32 %u.sroa.0.2.ph, i32 %v.sroa.0.1)
  %14 = sub i32 %spec.select, %spec.select22
  %15 = icmp eq i32 %14, 0
  br i1 %15, label %bb17, label %bb11.outer

bb11.outer:                                       ; preds = %bb8, %bb13
  %v.sroa.0.1.ph = phi i32 [ %14, %bb13 ], [ %v.sroa.0.0.lcssa, %bb8 ]
  %u.sroa.0.2.ph = phi i32 [ %spec.select22, %bb13 ], [ %u.sroa.0.1, %bb8 ]
  br label %bb11

bb17:                                             ; preds = %bb13
  %16 = shl i32 %spec.select22, %shift.sroa.0.0.lcssa
  br label %bb19
}

; suite::arith::icbrt
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 0, 2048) i32 @_RNvNtCs1ehhdq5GgEF_5suite5arith5icbrt(i32 noundef %0) unnamed_addr #0 !guid !39 {
start:
  %_13.not = icmp ugt i32 %0, 1073741823
  %.neg = select i1 %_13.not, i32 -1073741824, i32 0
  %spec.select8 = add i32 %.neg, %0
  %1 = select i1 %_13.not, i32 2, i32 0
  %_8.1 = select i1 %_13.not, i32 6, i32 0
  %_10.1 = or disjoint i32 %1, 1
  %_7.1 = mul nuw nsw i32 %_8.1, %_10.1
  %_6.1 = shl nuw i32 %_7.1, 27
  %b.1 = or disjoint i32 %_6.1, 134217728
  %_13.not.1 = icmp ult i32 %spec.select8, %b.1
  %spec.select.1 = select i1 %_13.not.1, i32 %1, i32 %_10.1
  %2 = select i1 %_13.not.1, i32 0, i32 %b.1
  %spec.select8.1 = sub nuw i32 %spec.select8, %2
  %3 = shl nuw nsw i32 %spec.select.1, 1
  %_8.2 = mul nuw nsw i32 %spec.select.1, 6
  %_10.2 = or disjoint i32 %3, 1
  %_7.2 = mul nuw nsw i32 %_8.2, %_10.2
  %_6.2 = shl nuw i32 %_7.2, 24
  %b.2 = or disjoint i32 %_6.2, 16777216
  %_13.not.2 = icmp ult i32 %spec.select8.1, %b.2
  %spec.select.2 = select i1 %_13.not.2, i32 %3, i32 %_10.2
  %4 = select i1 %_13.not.2, i32 0, i32 %b.2
  %spec.select8.2 = sub nuw i32 %spec.select8.1, %4
  %5 = shl nuw nsw i32 %spec.select.2, 1
  %_8.3 = mul nuw nsw i32 %spec.select.2, 6
  %_10.3 = or disjoint i32 %5, 1
  %_7.3 = mul nuw nsw i32 %_8.3, %_10.3
  %_6.3 = shl i32 %_7.3, 21
  %b.3 = or disjoint i32 %_6.3, 2097152
  %_13.not.3 = icmp ult i32 %spec.select8.2, %b.3
  %spec.select.3 = select i1 %_13.not.3, i32 %5, i32 %_10.3
  %6 = select i1 %_13.not.3, i32 0, i32 %b.3
  %spec.select8.3 = sub nuw i32 %spec.select8.2, %6
  %7 = shl nuw nsw i32 %spec.select.3, 1
  %_8.4 = mul nuw nsw i32 %spec.select.3, 6
  %_10.4 = or disjoint i32 %7, 1
  %_7.4 = mul nuw nsw i32 %_8.4, %_10.4
  %_6.4 = shl i32 %_7.4, 18
  %b.4 = or disjoint i32 %_6.4, 262144
  %_13.not.4 = icmp ult i32 %spec.select8.3, %b.4
  %spec.select.4 = select i1 %_13.not.4, i32 %7, i32 %_10.4
  %8 = select i1 %_13.not.4, i32 0, i32 %b.4
  %spec.select8.4 = sub nuw i32 %spec.select8.3, %8
  %9 = shl nuw nsw i32 %spec.select.4, 1
  %_8.5 = mul nuw nsw i32 %spec.select.4, 6
  %_10.5 = or disjoint i32 %9, 1
  %_7.5 = mul nuw nsw i32 %_8.5, %_10.5
  %_6.5 = shl i32 %_7.5, 15
  %b.5 = or disjoint i32 %_6.5, 32768
  %_13.not.5 = icmp ult i32 %spec.select8.4, %b.5
  %spec.select.5 = select i1 %_13.not.5, i32 %9, i32 %_10.5
  %10 = select i1 %_13.not.5, i32 0, i32 %b.5
  %spec.select8.5 = sub nuw i32 %spec.select8.4, %10
  %11 = shl nuw nsw i32 %spec.select.5, 1
  %_8.6 = mul nuw nsw i32 %spec.select.5, 6
  %_10.6 = or disjoint i32 %11, 1
  %_7.6 = mul nuw nsw i32 %_8.6, %_10.6
  %_6.6 = shl i32 %_7.6, 12
  %b.6 = or disjoint i32 %_6.6, 4096
  %_13.not.6 = icmp ult i32 %spec.select8.5, %b.6
  %spec.select.6 = select i1 %_13.not.6, i32 %11, i32 %_10.6
  %12 = select i1 %_13.not.6, i32 0, i32 %b.6
  %spec.select8.6 = sub nuw i32 %spec.select8.5, %12
  %13 = shl nuw nsw i32 %spec.select.6, 1
  %_8.7 = mul nuw nsw i32 %spec.select.6, 6
  %_10.7 = or disjoint i32 %13, 1
  %_7.7 = mul nuw nsw i32 %_8.7, %_10.7
  %_6.7 = shl i32 %_7.7, 9
  %b.7 = or disjoint i32 %_6.7, 512
  %_13.not.7 = icmp ult i32 %spec.select8.6, %b.7
  %spec.select.7 = select i1 %_13.not.7, i32 %13, i32 %_10.7
  %14 = select i1 %_13.not.7, i32 0, i32 %b.7
  %spec.select8.7 = sub nuw i32 %spec.select8.6, %14
  %15 = shl nuw nsw i32 %spec.select.7, 1
  %_8.8 = mul nuw nsw i32 %spec.select.7, 6
  %_10.8 = or disjoint i32 %15, 1
  %_7.8 = mul nuw nsw i32 %_8.8, %_10.8
  %_6.8 = shl i32 %_7.8, 6
  %b.8 = or disjoint i32 %_6.8, 64
  %_13.not.8 = icmp ult i32 %spec.select8.7, %b.8
  %spec.select.8 = select i1 %_13.not.8, i32 %15, i32 %_10.8
  %16 = select i1 %_13.not.8, i32 0, i32 %b.8
  %spec.select8.8 = sub nuw i32 %spec.select8.7, %16
  %17 = shl nuw nsw i32 %spec.select.8, 1
  %_8.9 = mul nuw nsw i32 %spec.select.8, 6
  %_10.9 = or disjoint i32 %17, 1
  %_7.9 = mul nuw nsw i32 %_8.9, %_10.9
  %_6.9 = shl i32 %_7.9, 3
  %b.9 = or disjoint i32 %_6.9, 8
  %_13.not.9 = icmp ult i32 %spec.select8.8, %b.9
  %spec.select.9 = select i1 %_13.not.9, i32 %17, i32 %_10.9
  %18 = select i1 %_13.not.9, i32 0, i32 %b.9
  %spec.select8.9 = sub nuw i32 %spec.select8.8, %18
  %19 = shl nuw nsw i32 %spec.select.9, 1
  %_8.10 = mul nuw nsw i32 %spec.select.9, 6
  %_10.10 = or disjoint i32 %19, 1
  %_7.10 = mul nuw nsw i32 %_8.10, %_10.10
  %_13.not.10.not = icmp ugt i32 %spec.select8.9, %_7.10
  %spec.select.10 = select i1 %_13.not.10.not, i32 %_10.10, i32 %19
  ret i32 %spec.select.10
}

; suite::arith::isqrt
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 0, 65536) i32 @_RNvNtCs1ehhdq5GgEF_5suite5arith5isqrt(i32 noundef %0) unnamed_addr #0 !guid !40 {
start:
  %_7.not = icmp ult i32 %0, 1073741824
  %1 = select i1 %_7.not, i32 0, i32 1073741824
  %.neg = select i1 %_7.not, i32 0, i32 -1073741824
  %x.sroa.0.1 = add i32 %.neg, %0
  %b.1 = or disjoint i32 %1, 268435456
  %2 = lshr exact i32 %1, 1
  %_7.not.1 = icmp ult i32 %x.sroa.0.1, %b.1
  %3 = select i1 %_7.not.1, i32 0, i32 268435456
  %y.sroa.0.1.1 = or disjoint i32 %3, %2
  %4 = select i1 %_7.not.1, i32 0, i32 %b.1
  %x.sroa.0.1.1 = sub nuw i32 %x.sroa.0.1, %4
  %b.2 = or disjoint i32 %y.sroa.0.1.1, 67108864
  %5 = lshr exact i32 %y.sroa.0.1.1, 1
  %_7.not.2 = icmp ult i32 %x.sroa.0.1.1, %b.2
  %6 = select i1 %_7.not.2, i32 0, i32 67108864
  %y.sroa.0.1.2 = or disjoint i32 %6, %5
  %7 = select i1 %_7.not.2, i32 0, i32 %b.2
  %x.sroa.0.1.2 = sub nuw i32 %x.sroa.0.1.1, %7
  %b.3 = or disjoint i32 %y.sroa.0.1.2, 16777216
  %8 = lshr exact i32 %y.sroa.0.1.2, 1
  %_7.not.3 = icmp ult i32 %x.sroa.0.1.2, %b.3
  %9 = select i1 %_7.not.3, i32 0, i32 16777216
  %y.sroa.0.1.3 = or i32 %9, %8
  %10 = select i1 %_7.not.3, i32 0, i32 %b.3
  %x.sroa.0.1.3 = sub nuw i32 %x.sroa.0.1.2, %10
  %b.4 = or i32 %y.sroa.0.1.3, 4194304
  %11 = lshr i32 %y.sroa.0.1.3, 1
  %_7.not.4 = icmp ult i32 %x.sroa.0.1.3, %b.4
  %12 = select i1 %_7.not.4, i32 0, i32 4194304
  %y.sroa.0.1.4 = or i32 %12, %11
  %13 = select i1 %_7.not.4, i32 0, i32 %b.4
  %x.sroa.0.1.4 = sub nuw i32 %x.sroa.0.1.3, %13
  %b.5 = or i32 %y.sroa.0.1.4, 1048576
  %14 = lshr i32 %y.sroa.0.1.4, 1
  %_7.not.5 = icmp ult i32 %x.sroa.0.1.4, %b.5
  %15 = select i1 %_7.not.5, i32 0, i32 1048576
  %y.sroa.0.1.5 = or i32 %15, %14
  %16 = select i1 %_7.not.5, i32 0, i32 %b.5
  %x.sroa.0.1.5 = sub nuw i32 %x.sroa.0.1.4, %16
  %b.6 = or i32 %y.sroa.0.1.5, 262144
  %17 = lshr i32 %y.sroa.0.1.5, 1
  %_7.not.6 = icmp ult i32 %x.sroa.0.1.5, %b.6
  %18 = select i1 %_7.not.6, i32 0, i32 262144
  %y.sroa.0.1.6 = or i32 %18, %17
  %19 = select i1 %_7.not.6, i32 0, i32 %b.6
  %x.sroa.0.1.6 = sub nuw i32 %x.sroa.0.1.5, %19
  %b.7 = or i32 %y.sroa.0.1.6, 65536
  %20 = lshr i32 %y.sroa.0.1.6, 1
  %_7.not.7 = icmp ult i32 %x.sroa.0.1.6, %b.7
  %21 = select i1 %_7.not.7, i32 0, i32 65536
  %y.sroa.0.1.7 = or i32 %21, %20
  %22 = select i1 %_7.not.7, i32 0, i32 %b.7
  %x.sroa.0.1.7 = sub nuw i32 %x.sroa.0.1.6, %22
  %b.8 = or i32 %y.sroa.0.1.7, 16384
  %23 = lshr i32 %y.sroa.0.1.7, 1
  %_7.not.8 = icmp ult i32 %x.sroa.0.1.7, %b.8
  %24 = select i1 %_7.not.8, i32 0, i32 16384
  %y.sroa.0.1.8 = or i32 %24, %23
  %25 = select i1 %_7.not.8, i32 0, i32 %b.8
  %x.sroa.0.1.8 = sub nuw i32 %x.sroa.0.1.7, %25
  %b.9 = or i32 %y.sroa.0.1.8, 4096
  %26 = lshr i32 %y.sroa.0.1.8, 1
  %_7.not.9 = icmp ult i32 %x.sroa.0.1.8, %b.9
  %27 = select i1 %_7.not.9, i32 0, i32 4096
  %y.sroa.0.1.9 = or i32 %27, %26
  %28 = select i1 %_7.not.9, i32 0, i32 %b.9
  %x.sroa.0.1.9 = sub nuw i32 %x.sroa.0.1.8, %28
  %b.10 = or i32 %y.sroa.0.1.9, 1024
  %29 = lshr i32 %y.sroa.0.1.9, 1
  %_7.not.10 = icmp ult i32 %x.sroa.0.1.9, %b.10
  %30 = select i1 %_7.not.10, i32 0, i32 1024
  %y.sroa.0.1.10 = or i32 %30, %29
  %31 = select i1 %_7.not.10, i32 0, i32 %b.10
  %x.sroa.0.1.10 = sub nuw i32 %x.sroa.0.1.9, %31
  %b.11 = or i32 %y.sroa.0.1.10, 256
  %32 = lshr i32 %y.sroa.0.1.10, 1
  %_7.not.11 = icmp ult i32 %x.sroa.0.1.10, %b.11
  %33 = select i1 %_7.not.11, i32 0, i32 256
  %y.sroa.0.1.11 = or i32 %33, %32
  %34 = select i1 %_7.not.11, i32 0, i32 %b.11
  %x.sroa.0.1.11 = sub nuw i32 %x.sroa.0.1.10, %34
  %b.12 = or i32 %y.sroa.0.1.11, 64
  %35 = lshr i32 %y.sroa.0.1.11, 1
  %_7.not.12 = icmp ult i32 %x.sroa.0.1.11, %b.12
  %36 = select i1 %_7.not.12, i32 0, i32 64
  %y.sroa.0.1.12 = or i32 %36, %35
  %37 = select i1 %_7.not.12, i32 0, i32 %b.12
  %x.sroa.0.1.12 = sub nuw i32 %x.sroa.0.1.11, %37
  %b.13 = or i32 %y.sroa.0.1.12, 16
  %38 = lshr i32 %y.sroa.0.1.12, 1
  %_7.not.13 = icmp ult i32 %x.sroa.0.1.12, %b.13
  %39 = select i1 %_7.not.13, i32 0, i32 16
  %y.sroa.0.1.13 = or i32 %39, %38
  %40 = select i1 %_7.not.13, i32 0, i32 %b.13
  %x.sroa.0.1.13 = sub nuw i32 %x.sroa.0.1.12, %40
  %b.14 = or i32 %y.sroa.0.1.13, 4
  %41 = lshr i32 %y.sroa.0.1.13, 1
  %_7.not.14 = icmp ult i32 %x.sroa.0.1.13, %b.14
  %42 = select i1 %_7.not.14, i32 0, i32 4
  %y.sroa.0.1.14 = or i32 %42, %41
  %43 = select i1 %_7.not.14, i32 0, i32 %b.14
  %x.sroa.0.1.14 = sub nuw i32 %x.sroa.0.1.13, %43
  %b.15 = or i32 %y.sroa.0.1.14, 1
  %44 = lshr i32 %y.sroa.0.1.14, 1
  %_7.not.15 = icmp uge i32 %x.sroa.0.1.14, %b.15
  %45 = zext i1 %_7.not.15 to i32
  %y.sroa.0.1.15 = or i32 %44, %45
  ret i32 %y.sroa.0.1.15
}

; suite::arith::divu10
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 0, 429496730) i32 @_RNvNtCs1ehhdq5GgEF_5suite5arith6divu10(i32 noundef %n) unnamed_addr #0 !guid !41 {
start:
  %_3 = lshr i32 %n, 1
  %_4 = lshr i32 %n, 2
  %0 = add nuw i32 %_3, %_4
  %_5 = lshr i32 %0, 4
  %1 = add nuw i32 %_5, %0
  %_7 = lshr i32 %1, 8
  %2 = add nuw i32 %_7, %1
  %_9 = lshr i32 %2, 16
  %3 = add nuw i32 %_9, %2
  %4 = lshr i32 %3, 3
  %_12.neg = mul i32 %4, -10
  %r = add i32 %_12.neg, %n
  %_18 = icmp ugt i32 %r, 9
  %_0.i = zext i1 %_18 to i32
  %_0 = add nuw nsw i32 %4, %_0.i
  ret i32 %_0
}

; suite::arith::ilog10
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 -1, 10) i32 @_RNvNtCs1ehhdq5GgEF_5suite5arith6ilog10(i32 noundef %x) unnamed_addr #0 !guid !42 {
start:
  %_11 = icmp ugt i32 %x, 9
  %_0.i10 = zext i1 %_11 to i32
  %_13 = icmp ugt i32 %x, 99
  %_0.i9 = zext i1 %_13 to i32
  %_9 = add nuw nsw i32 %_0.i10, %_0.i9
  %_15 = icmp ugt i32 %x, 999
  %_0.i8 = zext i1 %_15 to i32
  %_8 = add nuw nsw i32 %_9, %_0.i8
  %_17 = icmp ugt i32 %x, 9999
  %_0.i7 = zext i1 %_17 to i32
  %_7 = add nuw nsw i32 %_8, %_0.i7
  %_19 = icmp ugt i32 %x, 99999
  %_0.i6 = zext i1 %_19 to i32
  %_6 = add nuw nsw i32 %_7, %_0.i6
  %_21 = icmp ugt i32 %x, 999999
  %_0.i5 = zext i1 %_21 to i32
  %_5 = add nuw nsw i32 %_6, %_0.i5
  %_23 = icmp ugt i32 %x, 9999999
  %_0.i4 = zext i1 %_23 to i32
  %_4 = add nuw nsw i32 %_5, %_0.i4
  %_25 = icmp ugt i32 %x, 99999999
  %_0.i3 = zext i1 %_25 to i32
  %_3 = add nuw nsw i32 %_4, %_0.i3
  %_27 = icmp ugt i32 %x, 999999999
  %_0.i2 = zext i1 %_27 to i32
  %_2 = add nuw nsw i32 %_3, %_0.i2
  %_29 = icmp eq i32 %x, 0
  %_0.i1.neg = sext i1 %_29 to i32
  %_0.i = add nsw i32 %_2, %_0.i1.neg
  ret i32 %_0.i
}

; suite::arith::modexp16
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef range(i32 0, 65535) i32 @_RNvNtCs1ehhdq5GgEF_5suite5arith8modexp16(i16 noundef zeroext %b, i32 noundef %0, i16 noundef zeroext %m) unnamed_addr #1 !guid !43 {
start:
  %_4 = icmp ult i16 %m, 2
  br i1 %_4, label %bb14, label %bb2

bb2:                                              ; preds = %start
  %_0.i9 = zext i16 %m to i32
  %_9.not11 = icmp eq i32 %0, 0
  br i1 %_9.not11, label %bb14, label %bb7.preheader

bb7.preheader:                                    ; preds = %bb2
  %1 = urem i16 %b, %m
  %base.sroa.0.010 = zext i16 %1 to i32
  br label %bb7

bb7:                                              ; preds = %bb7.preheader, %bb12
  %base.sroa.0.014 = phi i32 [ %base.sroa.0.0, %bb12 ], [ %base.sroa.0.010, %bb7.preheader ]
  %e.sroa.0.013 = phi i32 [ %3, %bb12 ], [ %0, %bb7.preheader ]
  %r.sroa.0.012 = phi i32 [ %r.sroa.0.2, %bb12 ], [ 1, %bb7.preheader ]
  %_11 = and i32 %e.sroa.0.013, 1
  %.not = icmp eq i32 %_11, 0
  br i1 %.not, label %bb12, label %bb9

bb14:                                             ; preds = %bb12, %bb2, %start
  %r.sroa.0.1 = phi i32 [ 0, %start ], [ 1, %bb2 ], [ %r.sroa.0.2, %bb12 ]
  ret i32 %r.sroa.0.1

bb9:                                              ; preds = %bb7
  %_13 = mul nuw i32 %base.sroa.0.014, %r.sroa.0.012
  %2 = urem i32 %_13, %_0.i9
  br label %bb12

bb12:                                             ; preds = %bb9, %bb7
  %r.sroa.0.2 = phi i32 [ %2, %bb9 ], [ %r.sroa.0.012, %bb7 ]
  %_15 = mul nuw i32 %base.sroa.0.014, %base.sroa.0.014
  %3 = lshr i32 %e.sroa.0.013, 1
  %base.sroa.0.0 = urem i32 %_15, %_0.i9
  %_9.not = icmp eq i32 %3, 0
  br i1 %_9.not, label %bb14, label %bb7
}

; suite::arith::avg_floor
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite5arith9avg_floor(i32 noundef %x, i32 noundef %y) unnamed_addr #0 !guid !44 {
start:
  %_3 = and i32 %y, %x
  %_5 = xor i32 %y, %x
  %_4 = lshr i32 %_5, 1
  %_0 = add i32 %_4, %_3
  ret i32 %_0
}

; suite::arith::fix16_div
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite5arith9fix16_div(i32 noundef %a, i32 noundef %b) unnamed_addr #1 !guid !45 {
start:
  %0 = icmp eq i32 %b, 0
  br i1 %0, label %bb34, label %bb2

bb2:                                              ; preds = %start
  %spec.select.i = tail call noundef range(i32 0, -2147483647) i32 @llvm.abs.i32(i32 %a, i1 false)
  %spec.select.i27 = tail call noundef range(i32 0, -2147483647) i32 @llvm.abs.i32(i32 %b, i1 false)
  %_730 = icmp ult i32 %spec.select.i27, %spec.select.i
  br i1 %_730, label %bb6, label %bb7

bb34:                                             ; preds = %bb24, %bb7, %start
  %_0.sroa.0.0 = phi i32 [ -2147483648, %bb7 ], [ -2147483648, %start ], [ %spec.select29, %bb24 ]
  ret i32 %_0.sroa.0.0

bb7:                                              ; preds = %bb6, %bb2
  %bit.sroa.0.0.lcssa = phi i32 [ 65536, %bb2 ], [ %3, %bb6 ]
  %divider.sroa.0.0.lcssa = phi i32 [ %spec.select.i27, %bb2 ], [ %2, %bb6 ]
  %1 = icmp eq i32 %bit.sroa.0.0.lcssa, 0
  br i1 %1, label %bb34, label %bb9

bb6:                                              ; preds = %bb2, %bb6
  %divider.sroa.0.032 = phi i32 [ %2, %bb6 ], [ %spec.select.i27, %bb2 ]
  %bit.sroa.0.031 = phi i32 [ %3, %bb6 ], [ 65536, %bb2 ]
  %2 = shl nuw i32 %divider.sroa.0.032, 1
  %3 = shl i32 %bit.sroa.0.031, 1
  %_7 = icmp ult i32 %2, %spec.select.i
  br i1 %_7, label %bb6, label %bb7

bb9:                                              ; preds = %bb7
  %4 = icmp sgt i32 %divider.sroa.0.0.lcssa, -1
  br i1 %4, label %bb15, label %bb10

bb10:                                             ; preds = %bb9
  %_13.not = icmp ult i32 %spec.select.i, %divider.sroa.0.0.lcssa
  %spec.select = select i1 %_13.not, i32 0, i32 %bit.sroa.0.0.lcssa
  %5 = select i1 %_13.not, i32 0, i32 %divider.sroa.0.0.lcssa
  %spec.select25 = sub nuw i32 %spec.select.i, %5
  %6 = lshr i32 %divider.sroa.0.0.lcssa, 1
  %7 = lshr exact i32 %bit.sroa.0.0.lcssa, 1
  br label %bb15

bb15:                                             ; preds = %bb9, %bb10
  %bit.sroa.0.1 = phi i32 [ %bit.sroa.0.0.lcssa, %bb9 ], [ %7, %bb10 ]
  %quotient.sroa.0.0 = phi i32 [ 0, %bb9 ], [ %spec.select, %bb10 ]
  %divider.sroa.0.1 = phi i32 [ %divider.sroa.0.0.lcssa, %bb9 ], [ %6, %bb10 ]
  %remainder.sroa.0.0 = phi i32 [ %spec.select.i, %bb9 ], [ %spec.select25, %bb10 ]
  %8 = icmp eq i32 %remainder.sroa.0.0, 0
  br i1 %8, label %bb24, label %bb18

bb24:                                             ; preds = %bb18, %bb15
  %quotient.sroa.0.2.lcssa = phi i32 [ %quotient.sroa.0.0, %bb15 ], [ %quotient.sroa.0.4, %bb18 ]
  %remainder.sroa.0.2.lcssa = phi i32 [ 0, %bb15 ], [ %13, %bb18 ]
  %_25.not = icmp uge i32 %remainder.sroa.0.2.lcssa, %divider.sroa.0.1
  %9 = zext i1 %_25.not to i32
  %spec.select26 = add i32 %quotient.sroa.0.2.lcssa, %9
  %_29 = xor i32 %b, %a
  %_0.i = sub i32 0, %spec.select26
  %10 = icmp slt i32 %_29, 0
  %spec.select29 = select i1 %10, i32 %_0.i, i32 %spec.select26
  br label %bb34

bb18:                                             ; preds = %bb15, %bb18
  %remainder.sroa.0.236 = phi i32 [ %13, %bb18 ], [ %remainder.sroa.0.0, %bb15 ]
  %quotient.sroa.0.235 = phi i32 [ %quotient.sroa.0.4, %bb18 ], [ %quotient.sroa.0.0, %bb15 ]
  %bit.sroa.0.234 = phi i32 [ %14, %bb18 ], [ %bit.sroa.0.1, %bb15 ]
  %_20.not = icmp ult i32 %remainder.sroa.0.236, %divider.sroa.0.1
  %11 = select i1 %_20.not, i32 0, i32 %bit.sroa.0.234
  %quotient.sroa.0.4 = or i32 %11, %quotient.sroa.0.235
  %12 = select i1 %_20.not, i32 0, i32 %divider.sroa.0.1
  %remainder.sroa.0.3 = sub nuw i32 %remainder.sroa.0.236, %12
  %13 = shl i32 %remainder.sroa.0.3, 1
  %14 = lshr i32 %bit.sroa.0.234, 1
  %15 = icmp eq i32 %14, 0
  %16 = icmp eq i32 %13, 0
  %or.cond = select i1 %15, i1 true, i1 %16
  br i1 %or.cond, label %bb24, label %bb18
}

; suite::arith::fix16_mul
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite5arith9fix16_mul(i32 noundef %a, i32 noundef %b) unnamed_addr #0 !guid !46 {
start:
  %hi_a = ashr i32 %a, 16
  %hi_b = ashr i32 %b, 16
  %lo_a = and i32 %a, 65535
  %lo_b = and i32 %b, 65535
  %_0.i16 = mul nsw i32 %hi_b, %hi_a
  %_0.i15 = mul nsw i32 %lo_b, %hi_a
  %_0.i14 = mul nsw i32 %hi_b, %lo_a
  %_0.i13 = add i32 %_0.i15, %_0.i14
  %_0.i19 = mul nuw i32 %lo_b, %lo_a
  %_17 = ashr i32 %_0.i13, 16
  %_0.i12 = add nsw i32 %_17, %_0.i16
  %_19 = shl i32 %_0.i13, 16
  %_0.i18 = add i32 %_19, %_0.i19
  %_21 = icmp ult i32 %_0.i18, %_0.i19
  %_0.i11 = zext i1 %_21 to i32
  %spec.select = add nsw i32 %_0.i12, %_0.i11
  %_25 = ashr i32 %spec.select, 31
  %_27 = ashr i32 %spec.select, 15
  %_24.not = icmp eq i32 %_25, %_27
  br i1 %_24.not, label %bb13, label %bb21

bb13:                                             ; preds = %start
  %_0.i21 = add i32 %_0.i18, -32768
  %_32.neg = ashr i32 %spec.select, 31
  %_0.i20 = add i32 %_0.i21, %_32.neg
  %_35 = icmp ugt i32 %_0.i20, %_0.i18
  %_0.i17 = sext i1 %_35 to i32
  %spec.select22 = add nsw i32 %spec.select, %_0.i17
  %r = tail call i32 @llvm.fshl.i32(i32 %spec.select22, i32 %_0.i20, i32 16)
  %_0.i = add i32 %r, 1
  br label %bb21

bb21:                                             ; preds = %start, %bb13
  %_0.sroa.0.0 = phi i32 [ %_0.i, %bb13 ], [ -2147483648, %start ]
  ret i32 %_0.sroa.0.0
}

; suite::adler32::update
; Function Attrs: nofree norecurse nosync nounwind memory(argmem: read)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite7adler326update(i32 noundef %adler, ptr noalias nofree noundef nonnull readonly captures(address) %data.0, i32 noundef range(i32 0, -2147483648) %data.1) unnamed_addr #3 !guid !47 {
start:
  %0 = and i32 %adler, 65535
  %1 = lshr i32 %adler, 16
  %_6.i = getelementptr inbounds nuw i8, ptr %data.0, i32 %data.1
  %_6.i4.not7 = icmp samesign eq i32 %data.1, 0
  br i1 %_6.i4.not7, label %bb6, label %bb5

bb5:                                              ; preds = %start, %bb5
  %a.sroa.0.010 = phi i32 [ %2, %bb5 ], [ %0, %start ]
  %b.sroa.0.09 = phi i32 [ %3, %bb5 ], [ %1, %start ]
  %iter.sroa.0.08 = phi ptr [ %spec.select, %bb5 ], [ %data.0, %start ]
  %spec.select = getelementptr inbounds nuw i8, ptr %iter.sroa.0.08, i32 1
  %byte = load i8, ptr %iter.sroa.0.08, align 1, !noundef !48
  %_0.i = zext i8 %byte to i32
  %_11 = add nuw nsw i32 %a.sroa.0.010, %_0.i
  %2 = urem i32 %_11, 65521
  %_13 = add nuw nsw i32 %2, %b.sroa.0.09
  %3 = urem i32 %_13, 65521
  %_6.i4.not = icmp eq ptr %spec.select, %_6.i
  br i1 %_6.i4.not, label %bb6, label %bb5

bb6:                                              ; preds = %bb5, %start
  %b.sroa.0.0.lcssa = phi i32 [ %1, %start ], [ %3, %bb5 ]
  %a.sroa.0.0.lcssa = phi i32 [ %0, %start ], [ %2, %bb5 ]
  %_15 = shl nuw i32 %b.sroa.0.0.lcssa, 16
  %_0 = or disjoint i32 %_15, %a.sroa.0.0.lcssa
  ret i32 %_0
}

; suite::adler32::checksum
; Function Attrs: nofree norecurse nosync nounwind memory(argmem: read)
define dso_local noundef range(i32 0, -983040) i32 @_RNvNtCs1ehhdq5GgEF_5suite7adler328checksum(ptr noalias nofree noundef nonnull readonly captures(address) %data.0, i32 noundef range(i32 0, -2147483648) %data.1) unnamed_addr #3 !guid !49 {
start:
  %_6.i.i = getelementptr inbounds nuw i8, ptr %data.0, i32 %data.1
  %_6.i4.not7.i = icmp samesign eq i32 %data.1, 0
  br i1 %_6.i4.not7.i, label %_RNvNtCs1ehhdq5GgEF_5suite7adler326update.exit, label %bb5.i

bb5.i:                                            ; preds = %start, %bb5.i
  %a.sroa.0.010.i = phi i32 [ %0, %bb5.i ], [ 1, %start ]
  %b.sroa.0.09.i = phi i32 [ %1, %bb5.i ], [ 0, %start ]
  %iter.sroa.0.08.i = phi ptr [ %spec.select.i, %bb5.i ], [ %data.0, %start ]
  %spec.select.i = getelementptr inbounds nuw i8, ptr %iter.sroa.0.08.i, i32 1
  %byte.i = load i8, ptr %iter.sroa.0.08.i, align 1, !alias.scope !50, !noundef !48
  %_0.i.i = zext i8 %byte.i to i32
  %_11.i = add nuw nsw i32 %a.sroa.0.010.i, %_0.i.i
  %0 = urem i32 %_11.i, 65521
  %_13.i = add nuw nsw i32 %0, %b.sroa.0.09.i
  %1 = urem i32 %_13.i, 65521
  %_6.i4.not.i = icmp eq ptr %spec.select.i, %_6.i.i
  br i1 %_6.i4.not.i, label %_RNvNtCs1ehhdq5GgEF_5suite7adler326update.exit.loopexit, label %bb5.i

_RNvNtCs1ehhdq5GgEF_5suite7adler326update.exit.loopexit: ; preds = %bb5.i
  %2 = shl nuw i32 %1, 16
  %3 = or disjoint i32 %2, %0
  br label %_RNvNtCs1ehhdq5GgEF_5suite7adler326update.exit

_RNvNtCs1ehhdq5GgEF_5suite7adler326update.exit:   ; preds = %_RNvNtCs1ehhdq5GgEF_5suite7adler326update.exit.loopexit, %start
  %_0.i = phi i32 [ 1, %start ], [ %3, %_RNvNtCs1ehhdq5GgEF_5suite7adler326update.exit.loopexit ]
  ret i32 %_0.i
}

; suite::compare::add_carries
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 0, 2) i32 @_RNvNtCs1ehhdq5GgEF_5suite7compare11add_carries(i32 noundef %x, i32 noundef %y) unnamed_addr #0 !guid !53 {
start:
  %_0.i = add i32 %y, %x
  %_5 = and i32 %y, %x
  %_7 = or i32 %y, %x
  %_8 = xor i32 %_0.i, -1
  %_6 = and i32 %_7, %_8
  %_4 = or i32 %_6, %_5
  %_0 = lshr i32 %_4, 31
  ret i32 %_0
}

; suite::compare::add_overflows
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 0, 2) i32 @_RNvNtCs1ehhdq5GgEF_5suite7compare13add_overflows(i32 noundef %x, i32 noundef %y) unnamed_addr #0 !guid !54 {
start:
  %_0.i = add i32 %y, %x
  %_5 = xor i32 %_0.i, %x
  %_6 = xor i32 %_0.i, %y
  %_4 = and i32 %_5, %_6
  %_0 = lshr i32 %_4, 31
  ret i32 %_0
}

; suite::compare::sub_overflows
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 0, 2) i32 @_RNvNtCs1ehhdq5GgEF_5suite7compare13sub_overflows(i32 noundef %x, i32 noundef %y) unnamed_addr #0 !guid !55 {
start:
  %_0.i = sub i32 %x, %y
  %_5 = xor i32 %y, %x
  %_6 = xor i32 %_0.i, %x
  %_4 = and i32 %_6, %_5
  %_0 = lshr i32 %_4, 31
  ret i32 %_0
}

; suite::compare::in_bounds_direct
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 0, 2) i32 @_RNvNtCs1ehhdq5GgEF_5suite7compare16in_bounds_direct(i32 noundef %x, i32 noundef %a, i32 noundef %b) unnamed_addr #0 !guid !56 {
start:
  %_5.not = icmp sge i32 %x, %a
  %0 = icmp sle i32 %x, %b
  %_4.sroa.0.0.off0 = and i1 %_5.not, %0
  %_0.i = zext i1 %_4.sroa.0.0.off0 to i32
  ret i32 %_0.i
}

; suite::compare::doz
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite7compare3doz(i32 noundef %x, i32 noundef %y) unnamed_addr #0 !guid !57 {
start:
  %_3.not = icmp slt i32 %x, %y
  %_0.i = sub i32 %x, %y
  %spec.select = select i1 %_3.not, i32 0, i32 %_0.i
  ret i32 %spec.select
}

; suite::compare::cmp3
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 -1, 2) i32 @_RNvNtCs1ehhdq5GgEF_5suite7compare4cmp3(i32 noundef %x, i32 noundef %y) unnamed_addr #0 !guid !58 {
start:
  %_0 = tail call i32 @llvm.scmp.i32.i32(i32 %x, i32 %y)
  ret i32 %_0
}

; suite::compare::sign
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite7compare4sign(i32 noundef %x) unnamed_addr #0 !guid !59 {
start:
  %_2 = ashr i32 %x, 31
  %_0.i = sub i32 0, %x
  %_4 = lshr i32 %_0.i, 31
  %_0 = or i32 %_2, %_4
  ret i32 %_0
}

; suite::compare::is_pow2
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 0, 2) i32 @_RNvNtCs1ehhdq5GgEF_5suite7compare7is_pow2(i32 noundef %v) unnamed_addr #0 !guid !60 {
start:
  %0 = tail call range(i32 0, 33) i32 @llvm.ctpop.i32(i32 %v)
  %_2.sroa.0.0.off0 = icmp eq i32 %0, 1
  %_0.i1 = zext i1 %_2.sroa.0.0.off0 to i32
  ret i32 %_0.i1
}

; suite::compare::max_doz
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite7compare7max_doz(i32 noundef %x, i32 noundef %y) unnamed_addr #0 !guid !61 {
start:
  %_0.i = tail call i32 @llvm.smax.i32(i32 %x, i32 %y)
  ret i32 %_0.i
}

; suite::compare::abs_diff
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite7compare8abs_diff(i32 noundef %x, i32 noundef %y) unnamed_addr #0 !guid !62 {
start:
  %_3.not = icmp sgt i32 %x, %y
  %_0.i = sub i32 %y, %x
  %_0.i1 = sub i32 %x, %y
  %_0.sroa.0.0 = select i1 %_3.not, i32 %_0.i1, i32 %_0.i
  ret i32 %_0.sroa.0.0
}

; suite::compare::sign_bth
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite7compare8sign_bth(i32 noundef %v) unnamed_addr #0 !guid !63 {
start:
  %_0 = tail call i32 @llvm.scmp.i32.i32(i32 %v, i32 0)
  ret i32 %_0
}

; suite::compare::in_bounds
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 0, 2) i32 @_RNvNtCs1ehhdq5GgEF_5suite7compare9in_bounds(i32 noundef %x, i32 noundef %a, i32 noundef %b) unnamed_addr #0 !guid !64 {
start:
  %_0.i1 = sub i32 %x, %a
  %_0.i = sub i32 %b, %a
  %_4 = icmp ule i32 %_0.i1, %_0.i
  %_0.i2 = zext i1 %_4 to i32
  ret i32 %_0.i2
}

; suite::compare::le_signed
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 0, 2) i32 @_RNvNtCs1ehhdq5GgEF_5suite7compare9le_signed(i32 noundef %x, i32 noundef %y) unnamed_addr #0 !guid !65 {
start:
  %_5 = xor i32 %y, -1
  %_4 = or i32 %x, %_5
  %_7 = xor i32 %y, %x
  %0 = xor i32 %y, -1
  %_8 = add i32 %x, %0
  %_6 = or i32 %_7, %_8
  %_3 = and i32 %_6, %_4
  %_0 = lshr i32 %_3, 31
  ret i32 %_0
}

; suite::checksum::crc32c_byte
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite8checksum11crc32c_byte(i32 noundef %crc1, i8 noundef zeroext %byte) unnamed_addr #0 !guid !66 {
start:
  %_0.i4 = zext i8 %byte to i32
  %0 = xor i32 %crc1, %_0.i4
  %_10 = and i32 %0, 1
  %_12 = lshr i32 %0, 1
  %1 = icmp eq i32 %_10, 0
  %_13 = select i1 %1, i32 0, i32 -2097792136
  %2 = xor i32 %_13, %_12
  %_12.1 = lshr i32 %2, 1
  %3 = and i32 %0, 2
  %4 = icmp eq i32 %3, 0
  %_13.1 = select i1 %4, i32 0, i32 -2097792136
  %5 = xor i32 %_13.1, %_12.1
  %_12.2 = lshr i32 %5, 1
  %6 = and i32 %0, 4
  %7 = icmp eq i32 %6, 0
  %_13.2 = select i1 %7, i32 0, i32 -2097792136
  %8 = xor i32 %_13.2, %_12.2
  %_12.3 = lshr i32 %8, 1
  %9 = and i32 %0, 8
  %10 = icmp eq i32 %9, 0
  %_13.3 = select i1 %10, i32 0, i32 -2097792136
  %11 = xor i32 %_13.3, %_12.3
  %12 = and i32 %2, 8
  %13 = icmp eq i32 %12, 0
  %_13.4 = select i1 %13, i32 0, i32 1098587580
  %14 = lshr i32 %11, 2
  %_12.5 = xor i32 %14, %_13.4
  %15 = and i32 %5, 8
  %16 = icmp eq i32 %15, 0
  %_13.5 = select i1 %16, i32 0, i32 -2097792136
  %17 = xor i32 %_13.5, %_12.5
  %18 = and i32 %8, 8
  %19 = icmp eq i32 %18, 0
  %_13.6 = select i1 %19, i32 0, i32 1098587580
  %20 = lshr i32 %17, 2
  %_12.7 = xor i32 %20, %_13.6
  %21 = and i32 %11, 8
  %22 = icmp eq i32 %21, 0
  %_13.7 = select i1 %22, i32 0, i32 -2097792136
  %23 = xor i32 %_13.7, %_12.7
  ret i32 %23
}

; suite::checksum::crc32c_word
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite8checksum11crc32c_word(i32 noundef %crc1, i32 noundef %word) unnamed_addr #1 !guid !67 {
start:
  %0 = xor i32 %word, %crc1
  br label %bb5

bb5:                                              ; preds = %start, %bb5
  %crc.sroa.0.06 = phi i32 [ %0, %start ], [ %2, %bb5 ]
  %iter.sroa.0.05 = phi i32 [ 0, %start ], [ %spec.select, %bb5 ]
  %spec.select = add nuw nsw i32 %iter.sroa.0.05, 1
  %_9 = and i32 %crc.sroa.0.06, 1
  %_11 = lshr i32 %crc.sroa.0.06, 1
  %1 = icmp eq i32 %_9, 0
  %_12 = select i1 %1, i32 0, i32 -2097792136
  %2 = xor i32 %_12, %_11
  %exitcond.not = icmp eq i32 %spec.select, 32
  br i1 %exitcond.not, label %bb6, label %bb5

bb6:                                              ; preds = %bb5
  ret i32 %2
}

; suite::checksum::adler32_byte
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs1ehhdq5GgEF_5suite8checksum12adler32_byte(i32 noundef %adler, i8 noundef zeroext %byte) unnamed_addr #0 !guid !68 {
start:
  %_4 = lshr i32 %adler, 16
  %0 = and i32 %adler, 65535
  %_0.i = zext i8 %byte to i32
  %1 = add nuw nsw i32 %0, %_0.i
  %_7 = icmp samesign ugt i32 %1, 65520
  %2 = add nsw i32 %1, -65521
  %spec.select = select i1 %_7, i32 %2, i32 %1
  %3 = add nsw i32 %spec.select, %_4
  %_10 = icmp ugt i32 %3, 65520
  %4 = shl i32 %3, 16
  %5 = add i32 %4, 983040
  %_12 = select i1 %_10, i32 %5, i32 %4
  %_0 = or i32 %_12, %spec.select
  ret i32 %_0
}

; suite::checksum::fletcher16_byte
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i16 0, -256) i16 @_RNvNtCs1ehhdq5GgEF_5suite8checksum15fletcher16_byte(i16 noundef zeroext %sums, i8 noundef zeroext %byte) unnamed_addr #0 !guid !69 {
start:
  %sum1 = and i16 %sums, 255
  %sum2 = lshr i16 %sums, 8
  %_0.i = zext i8 %byte to i16
  %_6 = add nuw nsw i16 %sum1, %_0.i
  %sum11 = urem i16 %_6, 255
  %_9 = add nuw nsw i16 %sum11, %sum2
  %sum22 = urem i16 %_9, 255
  %_10 = shl nuw i16 %sum22, 8
  %_0 = or disjoint i16 %_10, %sum11
  ret i16 %_0
}

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.fshl.i32(i32, i32, i32) #4

; core::panicking::panic_const::panic_const_div_by_zero
; Function Attrs: cold noinline noreturn nounwind
declare dso_local void @_RNvNtNtCsfdHVUBLYipf_4core9panicking11panic_const23panic_const_div_by_zero(ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16)) unnamed_addr #5

; Function Attrs: nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.bitreverse.i32(i32) #6

; Function Attrs: nocallback nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.abs.i32(i32, i1 immarg) #7

; Function Attrs: nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.umax.i32(i32, i32) #6

; Function Attrs: nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.umin.i32(i32, i32) #6

; Function Attrs: nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare range(i32 -1, 2) i32 @llvm.scmp.i32.i32(i32, i32) #6

; Function Attrs: nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.ctpop.i32(i32) #6

; Function Attrs: nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.smax.i32(i32, i32) #6

attributes #0 = { mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #1 = { nofree noinline norecurse nosync nounwind memory(none) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #2 = { noinline nounwind "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #3 = { nofree norecurse nosync nounwind memory(argmem: read) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #4 = { mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none) }
attributes #5 = { cold noinline noreturn nounwind "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #6 = { nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none) }
attributes #7 = { nocallback nofree nosync nounwind speculatable willreturn memory(none) }
attributes #8 = { noreturn nounwind }

!llvm.ident = !{!2}
!llvm.module.flags = !{!3}

!0 = !{i64 2772514042978438359}
!1 = !{i64 -387286505274779527}
!2 = !{!"rustc version 1.100.0 (0ef1bc386 2026-11-09)"}
!3 = !{i32 1, !"target-abi", !"ilp32"}
!4 = !{i64 2052994767003293771}
!5 = !{i64 734399422323081042}
!6 = !{i64 -1592263865975490007}
!7 = !{i64 -3106849697168354469}
!8 = !{i64 8996279652527948765}
!9 = !{i64 8941694965692407650}
!10 = !{i64 7362208885062870500}
!11 = !{i64 6915364611528404874}
!12 = !{i64 -5794014502044510968}
!13 = !{i64 -2137426894276824302}
!14 = !{i64 -9125656155425879729}
!15 = !{i64 -1056776547542065629}
!16 = !{i64 3125304531802231714}
!17 = !{i64 5968439588104920825}
!18 = !{i64 -3662239041881029529}
!19 = !{i64 -1942247460640569972}
!20 = !{i64 3773634626899438150}
!21 = !{i64 -8969226321609241124}
!22 = !{i64 -6152282907030313997}
!23 = !{i64 -8221529448877333410}
!24 = !{i64 -7818247292187408757}
!25 = !{i64 -6088945642538815361}
!26 = !{i64 -2234769372524277762}
!27 = !{i64 8462514951757380402}
!28 = !{i64 6352921196148822590}
!29 = !{i64 -4046713352280062134}
!30 = !{i64 1655250563462386710}
!31 = !{i64 -4564598317077890184}
!32 = !{i64 -4478995396486804170}
!33 = !{i64 -3676929963484531729}
!34 = !{i64 8341992445717572634}
!35 = !{i64 -2884892530006800031}
!36 = !{i64 -2671057301659057908}
!37 = !{i64 1084479571786150021}
!38 = !{i64 -8329514135918298316}
!39 = !{i64 -5512709442848562108}
!40 = !{i64 -6999542768773803156}
!41 = !{i64 -6143640674377223242}
!42 = !{i64 -6185642598419790776}
!43 = !{i64 1741711859060356464}
!44 = !{i64 -3304632047629719266}
!45 = !{i64 6883891621122776191}
!46 = !{i64 3132373395095271579}
!47 = !{i64 2458946948135736240}
!48 = !{}
!49 = !{i64 -4006931125818319648}
!50 = !{!51}
!51 = distinct !{!51, !52, !"_RNvNtCs1ehhdq5GgEF_5suite7adler326update: %data.0"}
!52 = distinct !{!52, !"_RNvNtCs1ehhdq5GgEF_5suite7adler326update"}
!53 = !{i64 3525119144932753101}
!54 = !{i64 -8110420174974780419}
!55 = !{i64 -3303928759648889330}
!56 = !{i64 3468663504298897057}
!57 = !{i64 5071230601811377380}
!58 = !{i64 8120041175189425703}
!59 = !{i64 -1649951102227299947}
!60 = !{i64 -5267974615556496377}
!61 = !{i64 -4107568045424739677}
!62 = !{i64 3474194243845969584}
!63 = !{i64 -3203993651488360262}
!64 = !{i64 1572361036624134733}
!65 = !{i64 -4830634367882021931}
!66 = !{i64 -7433880491114492352}
!67 = !{i64 -2362989678957719890}
!68 = !{i64 4412462026491496856}
!69 = !{i64 -376043785179812576}
