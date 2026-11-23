; GENERATED from crates/recant-lift-kernels/src/lib.rs by crates/recant-lift (recant-ir32); do not edit
; ModuleID = 'kernels.700f8cf91089dcd1-cgu.0'
source_filename = "kernels.700f8cf91089dcd1-cgu.0"
target datalayout = "e-m:e-p:32:32-i64:64-n32-S128"
target triple = "riscv32"

@alloc_3c9ce1c69c9cec5308ef7510567dc6cc = private unnamed_addr constant [38 x i8] c"crates/recant-lift-kernels/src/lib.rs\00", align 1, !guid !0
@alloc_b22210309b7da9207b50cf39040ae3e9 = private unnamed_addr constant <{ ptr, [12 x i8] }> <{ ptr @alloc_3c9ce1c69c9cec5308ef7510567dc6cc, [12 x i8] c"%\00\00\00\C8\00\00\00\0C\00\00\00" }>, align 4, !guid !1
@vtable.1 = private unnamed_addr constant <{ [12 x i8], ptr }> <{ [12 x i8] c"\00\00\00\00\01\00\00\00\01\00\00\00", ptr @_RNvXs5_NtNtCsfdHVUBLYipf_4core3num5errorNtB5_15TryFromIntErrorNtNtB9_3fmt5Debug3fmt }>, align 4, !guid !2
@_RNvNtCs9CuNn8IFgV9_7kernels5crc325TABLE = dso_local local_unnamed_addr constant [1024 x i8] c"\00\00\00\00\960\07w,a\0E\EE\BAQ\09\99\19\C4m\07\8F\F4jp5\A5c\E9\A3\95d\9E2\88\DB\0E\A4\B8\DCy\1E\E9\D5\E0\88\D9\D2\97+L\B6\09\BD|\B1~\07-\B8\E7\91\1D\BF\90d\10\B7\1D\F2 \B0jHq\B9\F3\DEA\BE\84}\D4\DA\1A\EB\E4\DDmQ\B5\D4\F4\C7\85\D3\83V\98l\13\C0\A8kdz\F9b\FD\EC\C9e\8AO\\\01\14\D9l\06cc=\0F\FA\F5\0D\08\8D\C8 n;^\10iL\E4A`\D5rqg\A2\D1\E4\03<G\D4\04K\FD\85\0D\D2k\B5\0A\A5\FA\A8\B55l\98\B2B\D6\C9\BB\DB@\F9\BC\AC\E3l\D82u\\\DFE\CF\0D\D6\DCY=\D1\AB\AC0\D9&:\00\DEQ\80Q\D7\C8\16a\D0\BF\B5\F4\B4!#\C4\B3V\99\95\BA\CF\0F\A5\BD\B8\9E\B8\02(\08\88\05_\B2\D9\0C\C6$\E9\0B\B1\87|o/\11LhX\AB\1Da\C1=-f\B6\90A\DCv\06q\DB\01\BC \D2\98*\10\D5\EF\89\85\B1q\1F\B5\B6\06\A5\E4\BF\9F3\D4\B8\E8\A2\C9\07x4\F9\00\0F\8E\A8\09\96\18\98\0E\E1\BB\0Dj\7F-=m\08\97ld\91\01\\c\E6\F4Qkkbal\1C\D80e\85N\00b\F2\ED\95\06l{\A5\01\1B\C1\F4\08\82W\C4\0F\F5\C6\D9\B0eP\E9\B7\12\EA\B8\BE\8B|\88\B9\FC\DF\1D\DDbI-\DA\15\F3|\D3\8CeL\D4\FBXa\B2M\CEQ\B5:t\00\BC\A3\E20\BB\D4A\A5\DFJ\D7\95\D8=m\C4\D1\A4\FB\F4\D6\D3j\E9iC\FC\D9n4F\88g\AD\D0\B8`\DAs-\04D\E5\1D\033_L\0A\AA\C9|\0D\DD<q\05P\AAA\02'\10\10\0B\BE\86 \0C\C9%\B5hW\B3\85o \09\D4f\B9\9F\E4a\CE\0E\F9\DE^\98\C9\D9)\22\98\D0\B0\B4\A8\D7\C7\17=\B3Y\81\0D\B4.;\\\BD\B7\ADl\BA\C0 \83\B8\ED\B6\B3\BF\9A\0C\E2\B6\03\9A\D2\B1t9G\D5\EA\AFw\D2\9D\15&\DB\04\83\16\DCs\12\0Bc\E3\84;d\94>jm\0D\A8Zjz\0B\CF\0E\E4\9D\FF\09\93'\AE\00\0A\B1\9E\07}D\93\0F\F0\D2\A3\08\87h\F2\01\1E\FE\C2\06i]Wb\F7\CBge\80q6l\19\E7\06knv\1B\D4\FE\E0+\D3\89Zz\DA\10\CCJ\DDgo\DF\B9\F9\F9\EF\BE\8EC\BE\B7\17\D5\8E\B0`\E8\A3\D6\D6~\93\D1\A1\C4\C2\D88R\F2\DFO\F1g\BB\D1gW\BC\A6\DD\06\B5?K6\B2H\DA+\0D\D8L\1B\0A\AF\F6J\036`z\04A\C3\EF`\DFU\DFg\A8\EF\8En1y\BEiF\8C\B3a\CB\1A\83f\BC\A0\D2o%6\E2hR\95w\0C\CC\03G\0B\BB\B9\16\02\22/&\05U\BE;\BA\C5(\0B\BD\B2\92Z\B4+\04j\B3\\\A7\FF\D7\C21\CF\D0\B5\8B\9E\D9,\1D\AE\DE[\B0\C2d\9B&\F2c\EC\9C\A3ju\0A\93m\02\A9\06\09\9C?6\0E\EB\85g\07r\13W\00\05\82J\BF\95\14z\B8\E2\AE+\B1{8\1B\B6\0C\9B\8E\D2\92\0D\BE\D5\E5\B7\EF\DC|!\DF\DB\0B\D4\D2\D3\86B\E2\D4\F1\F8\B3\DDhn\83\DA\1F\CD\16\BE\81[&\B9\F6\E1w\B0owG\B7\18\E6Z\08\88pj\0F\FF\CA;\06f\\\0B\01\11\FF\9Ee\8Fi\AEb\F8\D3\FFkaE\CFl\16x\E2\0A\A0\EE\D2\0D\D7T\83\04N\C2\B3\039a&g\A7\F7\16`\D0MGiI\DBwn>Jj\D1\AE\DCZ\D6\D9f\0B\DF@\F0;\D87S\AE\BC\A9\C5\9E\BB\DE\7F\CF\B2G\E9\FF\B50\1C\F2\BD\BD\8A\C2\BA\CA0\93\B3S\A6\A3\B4$\056\D0\BA\93\06\D7\CD)W\DET\BFg\D9#.zf\B3\B8Ja\C4\02\1Bh]\94+o*7\BE\0B\B4\A1\8E\0C\C3\1B\DF\05Z\8D\EF\02-", align 4, !guid !3
@alloc_a5f5f61a0a3ca4139bc520b612fa839f = private unnamed_addr constant [67 x i8] c"crates/recant-lift-kernels/src/../../recant-workloads/src/quant.rs\00", align 1, !guid !4
@alloc_253ee4b0fc43bfcab2c2fbcad91f75d9 = private unnamed_addr constant <{ ptr, [12 x i8] }> <{ ptr @alloc_a5f5f61a0a3ca4139bc520b612fa839f, [12 x i8] c"B\00\00\00\C0\00\00\00\07\00\00\00" }>, align 4, !guid !5
@alloc_cbe8703f6803762c8f49523cc49dff1a = private unnamed_addr constant [25 x i8] c"multiplier must be finite", align 1, !guid !6
@alloc_548b3e5cf678a5aec05cc383f3d991f7 = private unnamed_addr constant <{ ptr, [12 x i8] }> <{ ptr @alloc_a5f5f61a0a3ca4139bc520b612fa839f, [12 x i8] c"B\00\00\00>\00\00\00\05\00\00\00" }>, align 4, !guid !7
@alloc_218bec0d4e2643370fe42197f91a4995 = private unnamed_addr constant [36 x i8] c"assertion failed: q_fixed <= 1 << 31", align 1, !guid !8
@alloc_4b7549e4804c30c6cb6cab23c27d22fd = private unnamed_addr constant <{ ptr, [12 x i8] }> <{ ptr @alloc_a5f5f61a0a3ca4139bc520b612fa839f, [12 x i8] c"B\00\00\00J\00\00\00\05\00\00\00" }>, align 4, !guid !9
@alloc_09fc19d018444de6144645b07a3ab017 = private unnamed_addr constant [21 x i8] c"exponent out of range", align 1, !guid !10
@alloc_dd8780de05965533fd833b8104fd6cb4 = private unnamed_addr constant <{ ptr, [12 x i8] }> <{ ptr @alloc_a5f5f61a0a3ca4139bc520b612fa839f, [12 x i8] c"B\00\00\00p\00\00\00\05\00\00\00" }>, align 4, !guid !11
@alloc_2a715bf0e42d50a85bc979c67213a1a7 = private unnamed_addr constant [23 x i8] c"left shift out of range", align 1, !guid !12
@alloc_952ed145626985c73854d103ef09695b = private unnamed_addr constant <{ ptr, [12 x i8] }> <{ ptr @alloc_a5f5f61a0a3ca4139bc520b612fa839f, [12 x i8] c"B\00\00\00|\00\00\00\05\00\00\00" }>, align 4, !guid !13
@alloc_6529dfc6a1f7af4902b0cb8507245281 = private unnamed_addr constant [24 x i8] c"x\C2\B72^shift overflows i32", align 1, !guid !14
@alloc_13bccecf5d45d27651038fa7ade70663 = private unnamed_addr constant <{ ptr, [12 x i8] }> <{ ptr @alloc_a5f5f61a0a3ca4139bc520b612fa839f, [12 x i8] c"B\00\00\00}\00\00\006\00\00\00" }>, align 4, !guid !15
@alloc_a9d4c48c77227c2360691a0d9a1d7687 = private unnamed_addr constant [16 x i8] c"expand 32-byte k", align 4, !guid !16
@alloc_15b004bcbd07db16d481a29bbdde4c0d = private unnamed_addr constant [15 x i8] c"Q16.16 overflow", align 1, !guid !17
@alloc_69bf15fd3e978da2089b5bbbad6158b0 = private unnamed_addr constant [23 x i8] c"Q16.16 division by zero", align 1, !guid !18
@alloc_f9262318d0f0c1f35926e520e541281a = private unnamed_addr constant [28 x i8] c"matrix not positive definite", align 1, !guid !19
@alloc_c04ec3b757b5ea96b9c02edd3d57a08e = private unnamed_addr constant [30 x i8] c"\11min > max. min = \C0\08, max = \C0\00", align 1, !guid !20
@vtable.2 = private unnamed_addr constant <{ [12 x i8], ptr }> <{ [12 x i8] c"\00\00\00\00\04\00\00\00\04\00\00\00", ptr @_RNvXs1g_NtCsfdHVUBLYipf_4core3fmtRNtNtNtB8_3num5error12IntErrorKindNtB6_5Debug3fmtCs9CuNn8IFgV9_7kernels }>, align 4, !guid !21
@alloc_5cb263f26a5d50117adfcc5c7225745e = private unnamed_addr constant [15 x i8] c"TryFromIntError", align 1, !guid !22
@alloc_59ba7b9f7211443cd55a366616eef46a = private unnamed_addr constant [5 x i8] c"Empty", align 1, !guid !23
@alloc_00315c78e51d29fe6b3102a4c1ecf6ef = private unnamed_addr constant [12 x i8] c"InvalidDigit", align 1, !guid !24
@alloc_bd3a3f3879e0d5f64554753e977f58d4 = private unnamed_addr constant [11 x i8] c"PosOverflow", align 1, !guid !25
@alloc_0964bb2a4870637395c77a018495bd5c = private unnamed_addr constant [11 x i8] c"NegOverflow", align 1, !guid !26
@alloc_6566120a3a17f930e960a0863fcbd591 = private unnamed_addr constant [4 x i8] c"Zero", align 1, !guid !27
@alloc_6c17bac0c71cba42380f8445f4dcbd16 = private unnamed_addr constant [14 x i8] c"NotAPowerOfTwo", align 1, !guid !28
@alloc_ae6dc619079e3c3b08144a35532ecff7 = private unnamed_addr constant [2 x i8] c"()", align 1, !guid !29
@switch.table._RNvXNtCs9CuNn8IFgV9_7kernels3q16NtB2_8Q16ErrorNtNtCsfdHVUBLYipf_4core3fmt7Display3fmt = private unnamed_addr constant [3 x i8] c"\0F\17\1C", align 4, !guid !30
@switch.table._RNvXNtCs9CuNn8IFgV9_7kernels3q16NtB2_8Q16ErrorNtNtCsfdHVUBLYipf_4core3fmt7Display3fmt.1 = private unnamed_addr constant [3 x ptr] [ptr @alloc_15b004bcbd07db16d481a29bbdde4c0d, ptr @alloc_69bf15fd3e978da2089b5bbbad6158b0, ptr @alloc_f9262318d0f0c1f35926e520e541281a], align 4, !guid !31
@switch.table._RNvXs1g_NtCsfdHVUBLYipf_4core3fmtRNtNtNtB8_3num5error12IntErrorKindNtB6_5Debug3fmtCs9CuNn8IFgV9_7kernels = private unnamed_addr constant [6 x i8] c"\05\0C\0B\0B\04\0E", align 4, !guid !32
@switch.table._RNvXs1g_NtCsfdHVUBLYipf_4core3fmtRNtNtNtB8_3num5error12IntErrorKindNtB6_5Debug3fmtCs9CuNn8IFgV9_7kernels.2 = private unnamed_addr constant [6 x ptr] [ptr @alloc_59ba7b9f7211443cd55a366616eef46a, ptr @alloc_00315c78e51d29fe6b3102a4c1ecf6ef, ptr @alloc_bd3a3f3879e0d5f64554753e977f58d4, ptr @alloc_0964bb2a4870637395c77a018495bd5c, ptr @alloc_6566120a3a17f930e960a0863fcbd591, ptr @alloc_6c17bac0c71cba42380f8445f4dcbd16], align 4, !guid !33

; <core::option::Option<i128>>::zip::<i128>
; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: write)
define dso_local void @_RINvMNtCsfdHVUBLYipf_4core6optionINtB3_6OptionnE3zipnECs9CuNn8IFgV9_7kernels(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([40 x i8]) align 8 captures(none) dereferenceable(40) initializes((0, 8)) %_0, i64 noundef range(i64 0, 2) %self.0, i128 %self.1, i64 noundef range(i64 0, 2) %other.0, i128 %other.1) unnamed_addr #0 !guid !36 {
start:
  %0 = and i64 %other.0, %self.0
  %or.cond.not = icmp eq i64 %0, 0
  br i1 %or.cond.not, label %bb4, label %bb3

bb3:                                              ; preds = %start
  %1 = getelementptr inbounds nuw i8, ptr %_0, i32 8
  store i128 %self.1, ptr %1, align 8
  %2 = getelementptr inbounds nuw i8, ptr %_0, i32 24
  store i128 %other.1, ptr %2, align 8
  br label %bb4

bb4:                                              ; preds = %start, %bb3
  %storemerge = phi i64 [ 1, %bb3 ], [ 0, %start ]
  store i64 %storemerge, ptr %_0, align 8
  ret void
}

; <alloc::vec::Vec<kernels::quant::Requant>>::extend_trusted::<core::iter::adapters::map::Map<core::slice::iter::Iter<f32>, <kernels::quant::Requant>::per_channel::{closure#0}>>
; Function Attrs: nounwind
define dso_local void @_RINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB1K_5slice4iter4IterfENCNvMBI_BG_11per_channel0EEBK_(ptr noalias nofree noundef align 4 captures(none) dereferenceable(12) %self, ptr noalias nofree noundef readonly align 4 captures(none) dead_on_return dereferenceable(16) %iterator) unnamed_addr #1 !guid !37 {
start:
  %0 = getelementptr inbounds nuw i8, ptr %iterator, i32 4
  %_5.i.i = load ptr, ptr %0, align 4, !alias.scope !38, !noalias !43, !nonnull !46, !noundef !46
  %subtracted.i.i = load ptr, ptr %iterator, align 4, !alias.scope !38, !noalias !43, !nonnull !46, !noundef !46
  %1 = ptrtoint ptr %_5.i.i to i32
  %2 = ptrtoint ptr %subtracted.i.i to i32
  %3 = sub nuw i32 %1, %2
  %4 = lshr exact i32 %3, 2
  %5 = getelementptr inbounds nuw i8, ptr %self, i32 8
  %len.i = load i32, ptr %5, align 4, !alias.scope !47, !noundef !46
  %self2.i = load i32, ptr %self, align 4, !range !50, !alias.scope !47, !noundef !46
  %_9.i = sub i32 %self2.i, %len.i
  %_7.i = icmp ugt i32 %4, %_9.i
  br i1 %_7.i, label %bb1.i, label %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE7reserveBI_.exit, !prof !51

bb1.i:                                            ; preds = %start
; call <alloc::raw_vec::RawVecInner<_>>::reserve::do_reserve_and_handle::<alloc::alloc::Global>
  tail call void @_RINvNvMs5_NtCs2EW9f0pCjTn_5alloc7raw_vecINtB8_11RawVecInnerpE7reserve21do_reserve_and_handleNtNtBa_5alloc6GlobalECs9CuNn8IFgV9_7kernels(ptr noalias nofree noundef align 4 dereferenceable(12) %self, i32 noundef %len.i, i32 noundef %4, i32 noundef 4, i32 noundef 8) #30
  br label %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE7reserveBI_.exit

_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE7reserveBI_.exit: ; preds = %start, %bb1.i
  %6 = getelementptr inbounds nuw i8, ptr %self, i32 4
  %_25 = load ptr, ptr %6, align 4, !nonnull !46, !noundef !46
  %_26 = load i32, ptr %5, align 4, !noundef !46
  %_21.sroa.5.0.iterator.sroa_idx = getelementptr inbounds nuw i8, ptr %iterator, i32 8
  %_21.sroa.5.0.copyload = load ptr, ptr %_21.sroa.5.0.iterator.sroa_idx, align 4, !nonnull !46, !noundef !46
  %_21.sroa.6.0.iterator.sroa_idx = getelementptr inbounds nuw i8, ptr %iterator, i32 12
  %_21.sroa.6.0.copyload = load ptr, ptr %_21.sroa.6.0.iterator.sroa_idx, align 4, !nonnull !46, !noundef !46
  %7 = icmp eq ptr %subtracted.i.i, %_5.i.i
  br i1 %7, label %_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtBc_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1o_7Requant11per_channel0ENtNtNtBa_6traits8iterator8Iterator8for_eachNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3b_3VecB1S_E14extend_trustedB3_E0EB1q_.exit, label %bb8.i.i.i

bb8.i.i.i:                                        ; preds = %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE7reserveBI_.exit, %bb8.i.i.i
  %8 = phi i32 [ %11, %bb8.i.i.i ], [ %_26, %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE7reserveBI_.exit ]
  %i.sroa.0.0.i.i.i = phi i32 [ %_24.i.i.i, %bb8.i.i.i ], [ 0, %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE7reserveBI_.exit ]
  %_40.i.i.i = getelementptr inbounds nuw [4 x i8], ptr %subtracted.i.i, i32 %i.sroa.0.0.i.i.i
  tail call void @llvm.experimental.noalias.scope.decl(metadata !52)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !55)
  %sw.i.i.i.i.i = load float, ptr %_40.i.i.i, align 4, !alias.scope !58, !noalias !59, !noundef !46
  %_6.i.i.i.i.i = load double, ptr %_21.sroa.5.0.copyload, align 8, !noalias !70, !noundef !46
  %_0.i.i.i.i.i.i = fpext float %sw.i.i.i.i.i to double
  %_5.i.i.i.i.i = fmul double %_6.i.i.i.i.i, %_0.i.i.i.i.i.i
  %_8.i.i.i.i.i = load double, ptr %_21.sroa.6.0.copyload, align 8, !noalias !70, !noundef !46
  %_4.i.i.i.i.i = fdiv double %_5.i.i.i.i.i, %_8.i.i.i.i.i
; call kernels::quant::quantize_multiplier
  %9 = tail call { i32, i32 } @_RNvNtCs9CuNn8IFgV9_7kernels5quant19quantize_multiplier(double noundef %_4.i.i.i.i.i) #30, !noalias !70
  %_6.0.i.i.i.i = extractvalue { i32, i32 } %9, 0
  %_6.1.i.i.i.i = extractvalue { i32, i32 } %9, 1
  %_3.i.i.i.i.i.i = getelementptr inbounds nuw [8 x i8], ptr %_25, i32 %8
  store i32 %_6.0.i.i.i.i, ptr %_3.i.i.i.i.i.i, align 4, !noalias !71
  %10 = getelementptr inbounds nuw i8, ptr %_3.i.i.i.i.i.i, i32 4
  store i32 %_6.1.i.i.i.i, ptr %10, align 4, !noalias !71
  %11 = add i32 %8, 1
  %_24.i.i.i = add nuw i32 %i.sroa.0.0.i.i.i, 1
  %_25.i.i.i = icmp eq i32 %_24.i.i.i, %4
  br i1 %_25.i.i.i, label %_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtBc_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1o_7Requant11per_channel0ENtNtNtBa_6traits8iterator8Iterator8for_eachNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3b_3VecB1S_E14extend_trustedB3_E0EB1q_.exit, label %bb8.i.i.i

_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtBc_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1o_7Requant11per_channel0ENtNtNtBa_6traits8iterator8Iterator8for_eachNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3b_3VecB1S_E14extend_trustedB3_E0EB1q_.exit: ; preds = %bb8.i.i.i, %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE7reserveBI_.exit
  %storemerge.i.i = phi i32 [ %_26, %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE7reserveBI_.exit ], [ %11, %bb8.i.i.i ]
  store i32 %storemerge.i.i, ptr %5, align 4, !noalias !76
  ret void
}

; <alloc::vec::Vec<u8>>::extend_trusted::<core::iter::adapters::map::Map<core::iter::adapters::zip::Zip<core::slice::iter::Iter<u8>, core::array::iter::IntoIter<u8, 64>>, kernels::chacha20::encrypt::{closure#0}>>
; Function Attrs: nounwind
define dso_local void @_RINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB13_3zip3ZipINtNtNtB17_5slice4iter4IterhEINtNtNtB17_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3f_(ptr noalias nofree noundef align 4 captures(none) dereferenceable(12) %self, ptr noalias nofree noundef readonly align 4 captures(none) dead_on_return dereferenceable(88) %iterator) unnamed_addr #1 !guid !77 {
start:
  %0 = getelementptr inbounds nuw i8, ptr %iterator, i32 4
  %_5.i.i.i.i.i = load ptr, ptr %0, align 4, !alias.scope !78, !noalias !89, !nonnull !46, !noundef !46
  %subtracted.i.i.i.i.i = load ptr, ptr %iterator, align 4, !alias.scope !78, !noalias !89, !nonnull !46, !noundef !46
  %1 = ptrtoint ptr %_5.i.i.i.i.i to i32
  %2 = ptrtoint ptr %subtracted.i.i.i.i.i to i32
  %3 = sub nuw i32 %1, %2
  %_6.i.i.i = getelementptr inbounds nuw i8, ptr %iterator, i32 8
  %4 = getelementptr inbounds nuw i8, ptr %iterator, i32 12
  %_6.i.i.i.i.i = load i32, ptr %4, align 4, !alias.scope !94, !noalias !99, !noundef !46
  %_7.i.i.i.i.i = load i32, ptr %_6.i.i.i, align 4, !alias.scope !94, !noalias !99, !noundef !46
  %_4.i.i.i.i.i = sub nuw i32 %_6.i.i.i.i.i, %_7.i.i.i.i.i
  %size.i.i.i = tail call i32 @llvm.umin.i32(i32 %3, i32 %_4.i.i.i.i.i)
  %5 = getelementptr inbounds nuw i8, ptr %self, i32 8
  %len.i = load i32, ptr %5, align 4, !alias.scope !101, !noundef !46
  %self2.i = load i32, ptr %self, align 4, !range !50, !alias.scope !101, !noundef !46
  %_9.i = sub i32 %self2.i, %len.i
  %_7.i = icmp ugt i32 %size.i.i.i, %_9.i
  br i1 %_7.i, label %bb1.i, label %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels.exit, !prof !51

bb1.i:                                            ; preds = %start
; call <alloc::raw_vec::RawVecInner<_>>::reserve::do_reserve_and_handle::<alloc::alloc::Global>
  tail call void @_RINvNvMs5_NtCs2EW9f0pCjTn_5alloc7raw_vecINtB8_11RawVecInnerpE7reserve21do_reserve_and_handleNtNtBa_5alloc6GlobalECs9CuNn8IFgV9_7kernels(ptr noalias nofree noundef align 4 dereferenceable(12) %self, i32 noundef %len.i, i32 noundef %size.i.i.i, i32 noundef 1, i32 noundef 1) #30
  br label %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels.exit

_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels.exit: ; preds = %start, %bb1.i
  %6 = getelementptr inbounds nuw i8, ptr %self, i32 4
  %_25 = load ptr, ptr %6, align 4, !nonnull !46, !noundef !46
  %_26 = load i32, ptr %5, align 4, !noundef !46
  tail call void @llvm.experimental.noalias.scope.decl(metadata !104)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !107)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !110)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !113)
  %7 = getelementptr inbounds nuw i8, ptr %iterator, i32 4
  %_5.i.i.i.i.i.i.i = load ptr, ptr %7, align 4, !alias.scope !116, !noalias !123, !nonnull !46, !noundef !46
  %subtracted.i.i.i.i.i.i.i = load ptr, ptr %iterator, align 4, !alias.scope !116, !noalias !123, !nonnull !46, !noundef !46
  %8 = ptrtoint ptr %_5.i.i.i.i.i.i.i to i32
  %9 = ptrtoint ptr %subtracted.i.i.i.i.i.i.i to i32
  %10 = sub nuw i32 %8, %9
  %_6.i.i.i.i.i2 = getelementptr inbounds nuw i8, ptr %iterator, i32 8
  %11 = getelementptr inbounds nuw i8, ptr %iterator, i32 12
  %_6.i.i.i.i.i.i.i = load i32, ptr %11, align 4, !alias.scope !130, !noalias !135, !noundef !46
  %_7.i.i.i.i.i.i.i = load i32, ptr %_6.i.i.i.i.i2, align 4, !alias.scope !130, !noalias !135, !noundef !46
  %_4.i.i.i.i.i.i.i = sub nuw i32 %_6.i.i.i.i.i.i.i, %_7.i.i.i.i.i.i.i
  %size.i.i.i.i.i = tail call i32 @llvm.umin.i32(i32 %10, i32 %_4.i.i.i.i.i.i.i)
  %_154.not.i.i.i.i = icmp eq i32 %size.i.i.i.i.i, 0
  br i1 %_154.not.i.i.i.i, label %_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator8for_eachNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3M_3VechE14extend_trustedB3_E0EB2h_.exit, label %bb6.lr.ph.i.i.i.i

bb6.lr.ph.i.i.i.i:                                ; preds = %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels.exit
  %12 = getelementptr inbounds nuw i8, ptr %iterator, i32 80
  %_24.i.i.i.i = load i32, ptr %12, align 4, !alias.scope !137, !noalias !138, !noundef !46
  %slice.0.i.i.i.i.i = getelementptr inbounds nuw i8, ptr %iterator, i32 16
  %_20.i.i.i.i.i = getelementptr inbounds nuw i8, ptr %slice.0.i.i.i.i.i, i32 %_7.i.i.i.i.i.i.i
  br label %bb6.i.i.i.i

bb6.i.i.i.i:                                      ; preds = %bb6.i.i.i.i, %bb6.lr.ph.i.i.i.i
  %13 = phi i32 [ %_26, %bb6.lr.ph.i.i.i.i ], [ %14, %bb6.i.i.i.i ]
  %iter.sroa.0.05.i.i.i.i = phi i32 [ 0, %bb6.lr.ph.i.i.i.i ], [ %_19.i.i.i.i, %bb6.i.i.i.i ]
  %_19.i.i.i.i = add nuw i32 %iter.sroa.0.05.i.i.i.i, 1
  %idx.i.i.i.i = add i32 %iter.sroa.0.05.i.i.i.i, %_24.i.i.i.i
  %_3.i.i.i.i.i = getelementptr inbounds nuw i8, ptr %subtracted.i.i.i.i.i.i.i, i32 %idx.i.i.i.i
  %elem_ref.i.i.i.i.i = getelementptr inbounds nuw i8, ptr %_20.i.i.i.i.i, i32 %idx.i.i.i.i
  %_0.i.i.i.i.i = load i8, ptr %elem_ref.i.i.i.i.i, align 1, !alias.scope !139, !noalias !138, !noundef !46
  tail call void @llvm.experimental.noalias.scope.decl(metadata !142)
  %_3.i.i.i.i.i.i.i = load i8, ptr %_3.i.i.i.i.i, align 1, !alias.scope !145, !noalias !150, !noundef !46
  %_0.i.i.i.i.i.i.i = xor i8 %_3.i.i.i.i.i.i.i, %_0.i.i.i.i.i
  %_3.i.i1.i.i.i.i.i = getelementptr inbounds nuw i8, ptr %_25, i32 %13
  store i8 %_0.i.i.i.i.i.i.i, ptr %_3.i.i1.i.i.i.i.i, align 1, !noalias !152
  %14 = add i32 %13, 1
  %exitcond.not.i.i.i.i = icmp eq i32 %_19.i.i.i.i, %size.i.i.i.i.i
  br i1 %exitcond.not.i.i.i.i, label %_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator8for_eachNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3M_3VechE14extend_trustedB3_E0EB2h_.exit, label %bb6.i.i.i.i

_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator8for_eachNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3M_3VechE14extend_trustedB3_E0EB2h_.exit: ; preds = %bb6.i.i.i.i, %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels.exit
  %_5.sroa.4.0.i.i = phi i32 [ %_26, %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels.exit ], [ %14, %bb6.i.i.i.i ]
  store i32 %_5.sroa.4.0.i.i, ptr %5, align 4, !noalias !157
  ret void
}

; core::slice::copy_from_slice_impl::<u8>
; Function Attrs: nounwind
define dso_local void @_RINvNtCsfdHVUBLYipf_4core5slice20copy_from_slice_implhECs9CuNn8IFgV9_7kernels(ptr noalias nofree noundef nonnull writeonly captures(none) %dest.0, i32 noundef range(i32 0, -2147483648) %dest.1, ptr noalias nofree noundef nonnull readonly captures(none) %src.0, i32 noundef range(i32 0, -2147483648) %src.1, ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16) %0) unnamed_addr #1 !guid !168 {
start:
  %_3.not = icmp eq i32 %dest.1, %src.1
  br i1 %_3.not, label %bb5, label %bb1, !prof !169

bb1:                                              ; preds = %start
; call core::slice::copy_from_slice_impl::len_mismatch_fail
  tail call void @_RNvNvNtCsfdHVUBLYipf_4core5slice20copy_from_slice_impl17len_mismatch_fail(i32 noundef %dest.1, i32 noundef %src.1, ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16) %0) #31
  unreachable

bb5:                                              ; preds = %start
  tail call void @llvm.memcpy.p0.p0.i32(ptr nonnull align 1 %dest.0, ptr nonnull align 1 %src.0, i32 %dest.1, i1 false)
  ret void
}

; core::slice::copy_from_slice_impl::<u32>
; Function Attrs: nounwind
define dso_local void @_RINvNtCsfdHVUBLYipf_4core5slice20copy_from_slice_implmECs9CuNn8IFgV9_7kernels(ptr noalias nofree noundef nonnull writeonly align 4 captures(none) %dest.0, i32 noundef range(i32 0, 536870912) %dest.1, ptr noalias nofree noundef nonnull readonly align 4 captures(none) %src.0, i32 noundef range(i32 0, 536870912) %src.1, ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16) %0) unnamed_addr #1 !guid !170 {
start:
  %_3.not = icmp eq i32 %dest.1, %src.1
  br i1 %_3.not, label %bb5, label %bb1, !prof !169

bb1:                                              ; preds = %start
; call core::slice::copy_from_slice_impl::len_mismatch_fail
  tail call void @_RNvNvNtCsfdHVUBLYipf_4core5slice20copy_from_slice_impl17len_mismatch_fail(i32 noundef %dest.1, i32 noundef %src.1, ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16) %0) #31
  unreachable

bb5:                                              ; preds = %start
  %1 = shl nuw nsw i32 %dest.1, 2
  tail call void @llvm.memcpy.p0.p0.i32(ptr nonnull align 4 %dest.0, ptr nonnull align 4 %src.0, i32 %1, i1 false)
  ret void
}

; <alloc::raw_vec::RawVecInner<_>>::reserve::do_reserve_and_handle::<alloc::alloc::Global>
; Function Attrs: cold nounwind
define dso_local void @_RINvNvMs5_NtCs2EW9f0pCjTn_5alloc7raw_vecINtB8_11RawVecInnerpE7reserve21do_reserve_and_handleNtNtBa_5alloc6GlobalECs9CuNn8IFgV9_7kernels(ptr noalias nofree noundef align 4 captures(none) dereferenceable(8) %slf, i32 noundef %len, i32 noundef %additional, i32 noundef range(i32 1, -2147483647) %elem_layout.0, i32 noundef %elem_layout.1) unnamed_addr #2 !guid !171 {
start:
  %self3.i = alloca [12 x i8], align 4
  tail call void @llvm.experimental.noalias.scope.decl(metadata !172)
  %0 = icmp eq i32 %elem_layout.1, 0
  br i1 %0, label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner14grow_amortizedCs9CuNn8IFgV9_7kernels.exit, label %bb2.i, !prof !169

bb2.i:                                            ; preds = %start
  %_25.0.i = add i32 %additional, %len
  %_25.1.i = icmp ult i32 %_25.0.i, %len
  br i1 %_25.1.i, label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner14grow_amortizedCs9CuNn8IFgV9_7kernels.exit, label %bb9.i

bb9.i:                                            ; preds = %bb2.i
  %self5.i = load i32, ptr %slf, align 4, !range !50, !alias.scope !172, !noundef !46
  %v16.i = shl nuw i32 %self5.i, 1
  %cap.i = tail call i32 @llvm.umax.i32(i32 %v16.i, i32 %_25.0.i)
  %1 = icmp eq i32 %elem_layout.1, 1
  %_36.i = icmp ult i32 %elem_layout.1, 1025
  %..i = select i1 %_36.i, i32 4, i32 1
  %v1.sroa.0.0.i = select i1 %1, i32 8, i32 %..i
  %cap7.i = tail call i32 @llvm.umax.i32(i32 %v1.sroa.0.0.i, i32 %cap.i)
  call void @llvm.lifetime.start.p0(ptr nonnull %self3.i), !noalias !172
; call <alloc::raw_vec::RawVecInner>::finish_grow
  call void @_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner11finish_growCs9CuNn8IFgV9_7kernels(ptr noalias nofree noundef sret([12 x i8]) align 4 captures(none) dereferenceable(12) %self3.i, ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(8) %slf, i32 noundef %cap7.i, i32 noundef range(i32 1, -2147483647) %elem_layout.0, i32 noundef %elem_layout.1) #30
  %_37.i = load i32, ptr %self3.i, align 4, !range !175, !noalias !172, !noundef !46
  %2 = trunc nuw i32 %_37.i to i1
  %3 = getelementptr inbounds nuw i8, ptr %self3.i, i32 4
  br i1 %2, label %bb18.i, label %bb19.i

bb18.i:                                           ; preds = %bb9.i
  %e.0.i = load i32, ptr %3, align 4, !range !176, !noalias !172, !noundef !46
  %4 = getelementptr inbounds nuw i8, ptr %self3.i, i32 8
  %e.1.i = load i32, ptr %4, align 4, !noalias !172
  call void @llvm.lifetime.end.p0(ptr nonnull %self3.i), !noalias !172
  br label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner14grow_amortizedCs9CuNn8IFgV9_7kernels.exit

bb19.i:                                           ; preds = %bb9.i
  %v.0.i = load ptr, ptr %3, align 4, !noalias !172, !nonnull !46, !noundef !46
  call void @llvm.lifetime.end.p0(ptr nonnull %self3.i), !noalias !172
  %5 = getelementptr inbounds nuw i8, ptr %slf, i32 4
  store ptr %v.0.i, ptr %5, align 4, !alias.scope !172
  %6 = icmp sgt i32 %cap7.i, -1
  tail call void @llvm.assume(i1 %6)
  store i32 %cap7.i, ptr %slf, align 4, !alias.scope !172
  br label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner14grow_amortizedCs9CuNn8IFgV9_7kernels.exit

_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner14grow_amortizedCs9CuNn8IFgV9_7kernels.exit: ; preds = %start, %bb2.i, %bb18.i, %bb19.i
  %_0.sroa.5.0.i = phi i32 [ undef, %bb19.i ], [ undef, %start ], [ %e.1.i, %bb18.i ], [ undef, %bb2.i ]
  %_0.sroa.0.0.i = phi i32 [ -1, %bb19.i ], [ 0, %start ], [ %e.0.i, %bb18.i ], [ 0, %bb2.i ]
  %.not = icmp eq i32 %_0.sroa.0.0.i, -1
  br i1 %.not, label %bb3, label %bb2, !prof !169

bb2:                                              ; preds = %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner14grow_amortizedCs9CuNn8IFgV9_7kernels.exit
; call alloc::raw_vec::handle_error
  tail call void @_RNvNtCs2EW9f0pCjTn_5alloc7raw_vec12handle_error(i32 noundef %_0.sroa.0.0.i, i32 %_0.sroa.5.0.i) #31
  unreachable

bb3:                                              ; preds = %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner14grow_amortizedCs9CuNn8IFgV9_7kernels.exit
  ret void
}

; <core::iter::adapters::map::Map<core::iter::adapters::zip::Zip<core::slice::iter::Iter<u8>, core::array::iter::IntoIter<u8, 64>>, kernels::chacha20::encrypt::{closure#0}> as core::iter::traits::iterator::Iterator>::fold::<(), core::iter::traits::iterator::Iterator::for_each::call<u8, <alloc::vec::Vec<u8>>::extend_trusted<core::iter::adapters::map::Map<core::iter::adapters::zip::Zip<core::slice::iter::Iter<u8>, core::array::iter::IntoIter<u8, 64>>, kernels::chacha20::encrypt::{closure#0}>>::{closure#0}>::{closure#0}>
; Function Attrs: nofree norecurse nosync nounwind memory(readwrite, target_mem: none)
define dso_local void @_RINvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB6_3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator4folduNCINvNvB32_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4f_3VechE14extend_trustedBN_E0E0EB2n_(ptr noalias nofree noundef readonly align 4 captures(none) dead_on_return dereferenceable(88) %self, ptr noalias nofree noundef readonly align 4 captures(none) dead_on_return dereferenceable(12) %g) unnamed_addr #3 !guid !177 {
start:
  %_5.sroa.0.0.copyload = load ptr, ptr %g, align 4
  %_5.sroa.4.0.g.sroa_idx = getelementptr inbounds nuw i8, ptr %g, i32 4
  %_5.sroa.4.0.copyload = load i32, ptr %_5.sroa.4.0.g.sroa_idx, align 4
  %_5.sroa.7.0.g.sroa_idx = getelementptr inbounds nuw i8, ptr %g, i32 8
  %_5.sroa.7.0.copyload = load ptr, ptr %_5.sroa.7.0.g.sroa_idx, align 4
  tail call void @llvm.experimental.noalias.scope.decl(metadata !178)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !181)
  %0 = getelementptr inbounds nuw i8, ptr %self, i32 4
  %_5.i.i.i.i.i = load ptr, ptr %0, align 4, !alias.scope !184, !noalias !191, !nonnull !46, !noundef !46
  %subtracted.i.i.i.i.i = load ptr, ptr %self, align 4, !alias.scope !184, !noalias !191, !nonnull !46, !noundef !46
  %1 = ptrtoint ptr %_5.i.i.i.i.i to i32
  %2 = ptrtoint ptr %subtracted.i.i.i.i.i to i32
  %3 = sub nuw i32 %1, %2
  %_6.i.i.i = getelementptr inbounds nuw i8, ptr %self, i32 8
  %4 = getelementptr inbounds nuw i8, ptr %self, i32 12
  %_6.i.i.i.i.i = load i32, ptr %4, align 4, !alias.scope !196, !noalias !201, !noundef !46
  %_7.i.i.i.i.i = load i32, ptr %_6.i.i.i, align 4, !alias.scope !196, !noalias !201, !noundef !46
  %_4.i.i.i.i.i = sub nuw i32 %_6.i.i.i.i.i, %_7.i.i.i.i.i
  %size.i.i.i = tail call i32 @llvm.umin.i32(i32 %3, i32 %_4.i.i.i.i.i)
  %_154.not.i.i = icmp eq i32 %size.i.i.i, 0
  br i1 %_154.not.i.i, label %_RINvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENtNtNtB9_6traits8iterator8Iterator4folduNCINvNtB7_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvB20_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4r_3VechE14extend_trustedINtB2J_3MapBM_B38_EE0E0E0EB3e_.exit, label %bb6.lr.ph.i.i

bb6.lr.ph.i.i:                                    ; preds = %start
  %5 = getelementptr inbounds nuw i8, ptr %self, i32 80
  %_24.i.i = load i32, ptr %5, align 4, !alias.scope !203, !noalias !204, !noundef !46
  %slice.0.i.i.i = getelementptr inbounds nuw i8, ptr %self, i32 16
  %_20.i.i.i = getelementptr inbounds nuw i8, ptr %slice.0.i.i.i, i32 %_7.i.i.i.i.i
  br label %bb6.i.i

bb6.i.i:                                          ; preds = %bb6.i.i, %bb6.lr.ph.i.i
  %6 = phi i32 [ %_5.sroa.4.0.copyload, %bb6.lr.ph.i.i ], [ %7, %bb6.i.i ]
  %iter.sroa.0.05.i.i = phi i32 [ 0, %bb6.lr.ph.i.i ], [ %_19.i.i, %bb6.i.i ]
  %_19.i.i = add nuw i32 %iter.sroa.0.05.i.i, 1
  %idx.i.i = add i32 %iter.sroa.0.05.i.i, %_24.i.i
  %_3.i.i.i = getelementptr inbounds nuw i8, ptr %subtracted.i.i.i.i.i, i32 %idx.i.i
  %elem_ref.i.i.i = getelementptr inbounds nuw i8, ptr %_20.i.i.i, i32 %idx.i.i
  %_0.i.i.i = load i8, ptr %elem_ref.i.i.i, align 1, !alias.scope !205, !noalias !204, !noundef !46
  tail call void @llvm.experimental.noalias.scope.decl(metadata !208)
  %_3.i.i.i.i.i = load i8, ptr %_3.i.i.i, align 1, !alias.scope !211, !noalias !216, !noundef !46
  %_0.i.i.i.i.i = xor i8 %_3.i.i.i.i.i, %_0.i.i.i
  %_3.i.i1.i.i.i = getelementptr inbounds nuw i8, ptr %_5.sroa.7.0.copyload, i32 %6
  store i8 %_0.i.i.i.i.i, ptr %_3.i.i1.i.i.i, align 1, !noalias !218
  %7 = add i32 %6, 1
  %exitcond.not.i.i = icmp eq i32 %_19.i.i, %size.i.i.i
  br i1 %exitcond.not.i.i, label %_RINvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENtNtNtB9_6traits8iterator8Iterator4folduNCINvNtB7_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvB20_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4r_3VechE14extend_trustedINtB2J_3MapBM_B38_EE0E0E0EB3e_.exit, label %bb6.i.i

_RINvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENtNtNtB9_6traits8iterator8Iterator4folduNCINvNtB7_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvB20_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4r_3VechE14extend_trustedINtB2J_3MapBM_B38_EE0E0E0EB3e_.exit: ; preds = %bb6.i.i, %start
  %_5.sroa.4.0 = phi i32 [ %_5.sroa.4.0.copyload, %start ], [ %7, %bb6.i.i ]
  call void @llvm.assume(i1 true) [ "nonnull"(ptr %_5.sroa.0.0.copyload) ]
  store i32 %_5.sroa.4.0, ptr %_5.sroa.0.0.copyload, align 4, !noalias !223
  ret void
}

; <core::iter::adapters::map::Map<core::slice::iter::Iter<f32>, <kernels::quant::Requant>::per_channel::{closure#0}> as core::iter::traits::iterator::Iterator>::fold::<(), core::iter::traits::iterator::Iterator::for_each::call<kernels::quant::Requant, <alloc::vec::Vec<kernels::quant::Requant>>::extend_trusted<core::iter::adapters::map::Map<core::slice::iter::Iter<f32>, <kernels::quant::Requant>::per_channel::{closure#0}>>::{closure#0}>::{closure#0}>
; Function Attrs: nounwind
define dso_local void @_RINvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB6_3MapINtNtNtBc_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1u_7Requant11per_channel0ENtNtNtBa_6traits8iterator8Iterator4folduNCINvNvB2r_8for_each4callB1Y_NCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3H_3VecB1Y_E14extend_trustedBN_E0E0EB1w_(ptr noalias nofree noundef readonly align 4 captures(none) dead_on_return dereferenceable(16) %self, ptr noalias nofree noundef readonly align 4 captures(none) dead_on_return dereferenceable(12) %g) unnamed_addr #1 !guid !234 {
start:
  %_4.0 = load ptr, ptr %self, align 4, !nonnull !46, !noundef !46
  %0 = getelementptr inbounds nuw i8, ptr %self, i32 4
  %_4.1 = load ptr, ptr %0, align 4, !nonnull !46, !noundef !46
  %1 = getelementptr inbounds nuw i8, ptr %self, i32 8
  %f.0 = load ptr, ptr %1, align 4, !nonnull !46, !align !235, !noundef !46
  %2 = getelementptr inbounds nuw i8, ptr %self, i32 12
  %f.1 = load ptr, ptr %2, align 4, !nonnull !46, !align !235, !noundef !46
  %_5.sroa.0.0.copyload = load ptr, ptr %g, align 4
  %_5.sroa.5.0.g.sroa_idx = getelementptr inbounds nuw i8, ptr %g, i32 4
  %_5.sroa.5.0.copyload = load i32, ptr %_5.sroa.5.0.g.sroa_idx, align 4
  %_5.sroa.8.0.g.sroa_idx = getelementptr inbounds nuw i8, ptr %g, i32 8
  %_5.sroa.8.0.copyload = load ptr, ptr %_5.sroa.8.0.g.sroa_idx, align 4
  %3 = icmp eq ptr %_4.0, %_4.1
  br i1 %3, label %_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterfENtNtNtNtBb_4iter6traits8iterator8Iterator4folduNCINvNtNtBY_8adapters3map8map_foldRfNtNtCs9CuNn8IFgV9_7kernels5quant7RequantuNCNvMB2f_B2d_11per_channel0NCINvNvBS_8for_each4callB2d_NCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3U_3VecB2d_E14extend_trustedINtB1I_3MapBF_B2S_EE0E0E0EB2h_.exit, label %bb5.i

bb5.i:                                            ; preds = %start
  %4 = ptrtoint ptr %_4.1 to i32
  %5 = ptrtoint ptr %_4.0 to i32
  %6 = sub nuw i32 %4, %5
  %7 = lshr exact i32 %6, 2
  br label %bb8.i

bb8.i:                                            ; preds = %bb8.i, %bb5.i
  %8 = phi i32 [ %_5.sroa.5.0.copyload, %bb5.i ], [ %11, %bb8.i ]
  %i.sroa.0.0.i = phi i32 [ 0, %bb5.i ], [ %_24.i, %bb8.i ]
  %_40.i = getelementptr inbounds nuw [4 x i8], ptr %_4.0, i32 %i.sroa.0.0.i
  tail call void @llvm.experimental.noalias.scope.decl(metadata !236)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !239)
  %sw.i.i.i = load float, ptr %_40.i, align 4, !alias.scope !242, !noalias !243, !noundef !46
  %_6.i.i.i = load double, ptr %f.0, align 8, !noalias !248, !noundef !46
  %_0.i.i.i.i = fpext float %sw.i.i.i to double
  %_5.i.i.i = fmul double %_6.i.i.i, %_0.i.i.i.i
  %_8.i.i.i = load double, ptr %f.1, align 8, !noalias !248, !noundef !46
  %_4.i.i.i = fdiv double %_5.i.i.i, %_8.i.i.i
; call kernels::quant::quantize_multiplier
  %9 = tail call { i32, i32 } @_RNvNtCs9CuNn8IFgV9_7kernels5quant19quantize_multiplier(double noundef %_4.i.i.i) #30, !noalias !248
  %_6.0.i.i = extractvalue { i32, i32 } %9, 0
  %_6.1.i.i = extractvalue { i32, i32 } %9, 1
  %_3.i.i.i.i = getelementptr inbounds nuw [8 x i8], ptr %_5.sroa.8.0.copyload, i32 %8
  store i32 %_6.0.i.i, ptr %_3.i.i.i.i, align 4, !noalias !249
  %10 = getelementptr inbounds nuw i8, ptr %_3.i.i.i.i, i32 4
  store i32 %_6.1.i.i, ptr %10, align 4, !noalias !249
  %11 = add i32 %8, 1
  %_24.i = add nuw i32 %i.sroa.0.0.i, 1
  %_25.i = icmp eq i32 %_24.i, %7
  br i1 %_25.i, label %_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterfENtNtNtNtBb_4iter6traits8iterator8Iterator4folduNCINvNtNtBY_8adapters3map8map_foldRfNtNtCs9CuNn8IFgV9_7kernels5quant7RequantuNCNvMB2f_B2d_11per_channel0NCINvNvBS_8for_each4callB2d_NCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3U_3VecB2d_E14extend_trustedINtB1I_3MapBF_B2S_EE0E0E0EB2h_.exit, label %bb8.i

_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterfENtNtNtNtBb_4iter6traits8iterator8Iterator4folduNCINvNtNtBY_8adapters3map8map_foldRfNtNtCs9CuNn8IFgV9_7kernels5quant7RequantuNCNvMB2f_B2d_11per_channel0NCINvNvBS_8for_each4callB2d_NCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3U_3VecB2d_E14extend_trustedINtB1I_3MapBF_B2S_EE0E0E0EB2h_.exit: ; preds = %bb8.i, %start
  %storemerge = phi i32 [ %_5.sroa.5.0.copyload, %start ], [ %11, %bb8.i ]
  call void @llvm.assume(i1 true) [ "nonnull"(ptr %_5.sroa.0.0.copyload) ]
  store i32 %storemerge, ptr %_5.sroa.0.0.copyload, align 4, !noalias !254
  ret void
}

; kernels::crc32_byte
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels10crc32_byte(i32 noundef %crc, i8 noundef zeroext %byte) unnamed_addr #4 !guid !255 {
start:
  %_10.i = trunc i8 %byte to i1
  %shifted.i.i = lshr i32 %crc, 1
  %_5.i.i = trunc i32 %crc to i1
  %_4.i.i = xor i1 %_5.i.i, %_10.i
  %0 = xor i32 %shifted.i.i, -306674912
  %_0.sroa.0.0.i.i = select i1 %_4.i.i, i32 %0, i32 %shifted.i.i
  %1 = and i8 %byte, 2
  %_10.1.i = icmp ne i8 %1, 0
  %shifted.i.1.i = lshr i32 %_0.sroa.0.0.i.i, 1
  %_5.i.1.i = trunc i32 %_0.sroa.0.0.i.i to i1
  %_4.i.1.i = xor i1 %_10.1.i, %_5.i.1.i
  %2 = xor i32 %shifted.i.1.i, -306674912
  %_0.sroa.0.0.i.1.i = select i1 %_4.i.1.i, i32 %2, i32 %shifted.i.1.i
  %3 = and i8 %byte, 4
  %_10.2.i = icmp ne i8 %3, 0
  %shifted.i.2.i = lshr i32 %_0.sroa.0.0.i.1.i, 1
  %_5.i.2.i = trunc i32 %_0.sroa.0.0.i.1.i to i1
  %_4.i.2.i = xor i1 %_10.2.i, %_5.i.2.i
  %4 = xor i32 %shifted.i.2.i, -306674912
  %_0.sroa.0.0.i.2.i = select i1 %_4.i.2.i, i32 %4, i32 %shifted.i.2.i
  %5 = and i8 %byte, 8
  %_10.3.i = icmp ne i8 %5, 0
  %shifted.i.3.i = lshr i32 %_0.sroa.0.0.i.2.i, 1
  %_5.i.3.i = trunc i32 %_0.sroa.0.0.i.2.i to i1
  %_4.i.3.i = xor i1 %_10.3.i, %_5.i.3.i
  %6 = xor i32 %shifted.i.3.i, -306674912
  %_0.sroa.0.0.i.3.i = select i1 %_4.i.3.i, i32 %6, i32 %shifted.i.3.i
  %7 = and i8 %byte, 16
  %_10.4.i = icmp ne i8 %7, 0
  %shifted.i.4.i = lshr i32 %_0.sroa.0.0.i.3.i, 1
  %_5.i.4.i = trunc i32 %_0.sroa.0.0.i.3.i to i1
  %_4.i.4.i = xor i1 %_10.4.i, %_5.i.4.i
  %8 = xor i32 %shifted.i.4.i, -306674912
  %_0.sroa.0.0.i.4.i = select i1 %_4.i.4.i, i32 %8, i32 %shifted.i.4.i
  %9 = and i8 %byte, 32
  %_10.5.i = icmp ne i8 %9, 0
  %shifted.i.5.i = lshr i32 %_0.sroa.0.0.i.4.i, 1
  %_5.i.5.i = trunc i32 %_0.sroa.0.0.i.4.i to i1
  %_4.i.5.i = xor i1 %_10.5.i, %_5.i.5.i
  %10 = xor i32 %shifted.i.5.i, -306674912
  %_0.sroa.0.0.i.5.i = select i1 %_4.i.5.i, i32 %10, i32 %shifted.i.5.i
  %11 = and i8 %byte, 64
  %_10.6.i = icmp ne i8 %11, 0
  %shifted.i.6.i = lshr i32 %_0.sroa.0.0.i.5.i, 1
  %_5.i.6.i = trunc i32 %_0.sroa.0.0.i.5.i to i1
  %_4.i.6.i = xor i1 %_10.6.i, %_5.i.6.i
  %12 = xor i32 %shifted.i.6.i, -306674912
  %_0.sroa.0.0.i.6.i = select i1 %_4.i.6.i, i32 %12, i32 %shifted.i.6.i
  %_10.7.i = icmp slt i8 %byte, 0
  %shifted.i.7.i = lshr i32 %_0.sroa.0.0.i.6.i, 1
  %_5.i.7.i = trunc i32 %_0.sroa.0.0.i.6.i to i1
  %_4.i.7.i = xor i1 %_10.7.i, %_5.i.7.i
  %13 = xor i32 %shifted.i.7.i, -306674912
  %_0.sroa.0.0.i.7.i = select i1 %_4.i.7.i, i32 %13, i32 %shifted.i.7.i
  ret i32 %_0.sroa.0.0.i.7.i
}

; kernels::crc32_step
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels10crc32_step(i32 noundef %crc, i1 noundef zeroext %bit) unnamed_addr #4 !guid !256 {
start:
  %shifted.i = lshr i32 %crc, 1
  %_5.i = trunc i32 %crc to i1
  %_4.i = xor i1 %bit, %_5.i
  %0 = xor i32 %shifted.i, -306674912
  %_0.sroa.0.0.i = select i1 %_4.i, i32 %0, i32 %shifted.i
  ret i32 %_0.sroa.0.0.i
}

; kernels::ops_funnel
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels10ops_funnel(i32 noundef %a, i32 noundef %b, i32 noundef %n) unnamed_addr #4 !guid !257 {
start:
  %n1 = and i32 %n, 31
  %0 = icmp eq i32 %n1, 0
  %1 = tail call i32 @llvm.fshl.i32(i32 %a, i32 %b, i32 %n)
  %_0.sroa.0.0 = select i1 %0, i32 %a, i32 %1
  ret i32 %_0.sroa.0.0
}

; kernels::ops_minmax
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef range(i32 0, 16777216) i32 @_RNvCs9CuNn8IFgV9_7kernels10ops_minmax(i8 noundef signext %a, i8 noundef signext %b, i16 noundef zeroext %c, i16 noundef zeroext %d) unnamed_addr #4 !guid !258 {
start:
  %_0.i2 = tail call noundef i8 @llvm.smin.i8(i8 %a, i8 %b)
  %_0.i3 = tail call noundef i8 @llvm.smax.i8(i8 %a, i8 %b)
  %_8 = shl i8 %_0.i3, 1
  %_6 = xor i8 %_8, %_0.i2
  %_0.i4 = tail call noundef i16 @llvm.umin.i16(i16 %c, i16 %d)
  %_0.i5 = tail call noundef i16 @llvm.umax.i16(i16 %c, i16 %d)
  %_12 = lshr i16 %_0.i5, 1
  %u = xor i16 %_12, %_0.i4
  %_0.i = zext i8 %_6 to i32
  %_0.i1 = zext i16 %u to i32
  %_15 = shl nuw nsw i32 %_0.i1, 8
  %_0 = or disjoint i32 %_15, %_0.i
  ret i32 %_0
}

; kernels::ops_narrow
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i16 @_RNvCs9CuNn8IFgV9_7kernels10ops_narrow(i8 noundef zeroext %a, i16 noundef signext %b, i32 noundef %n) unnamed_addr #4 !guid !259 {
start:
  %_0.i1 = mul i8 %a, 3
  %_7 = lshr i8 %a, 2
  %_0.i = add i8 %_0.i1, %_7
  %_0.i5 = sext i8 %_0.i to i16
  %_0.i3 = sub i16 %b, %_0.i5
  %0 = trunc i32 %n to i16
  %_0.i7 = tail call noundef i16 @llvm.fshl.i16(i16 %_0.i3, i16 %_0.i3, i16 %0)
  %y = ashr i16 %_0.i7, 3
  %_13 = icmp slt i16 %y, %b
  %_0.i2 = mul nsw i16 %y, 5
  %_14 = lshr i16 %y, 1
  %z.sroa.0.0 = select i1 %_13, i16 %_0.i2, i16 %_14
  %_0.i6 = zext i8 %a to i16
  %_17 = shl nuw nsw i16 %_0.i6, 4
  %_0.i.lobit = lshr i8 %_0.i, 7
  %_0.i4 = zext nneg i8 %_0.i.lobit to i16
  %_16 = or disjoint i16 %_17, %_0.i4
  %_0 = xor i16 %_16, %z.sroa.0.0
  ret i16 %_0
}

; kernels::ops_shift8
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i8 @_RNvCs9CuNn8IFgV9_7kernels10ops_shift8(i8 noundef zeroext %a, i8 noundef zeroext %n) unnamed_addr #4 !guid !260 {
start:
  %0 = and i8 %n, 7
  %_0.i2 = shl i8 %a, %0
  %_0.i3 = lshr i8 %a, %0
  %_4 = xor i8 %_0.i2, %_0.i3
  %_0.i = ashr i8 %a, %0
  %_0 = xor i8 %_4, %_0.i
  ret i8 %_0
}

; kernels::ops_signed
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels10ops_signed(i32 noundef %a, i32 noundef %b, i32 noundef %s) unnamed_addr #4 !guid !261 {
start:
  %s1 = and i32 %s, 31
  %_0.i3 = sub i32 %a, %b
  %_7 = or i32 %b, 1
  %_0.i = mul i32 %_0.i3, %_7
  %_11 = ashr i32 %a, 7
  %_12 = ashr i32 %b, %s1
  %_10 = xor i32 %_12, %_11
  %_14 = lshr i32 %a, %s1
  %_9 = xor i32 %_10, %_14
  %_16 = shl i32 %a, %s1
  %m = xor i32 %_9, %_16
  %_17 = icmp slt i32 %a, %b
  %spec.select = select i1 %_17, i32 %a, i32 %_0.i
  %_0.i8 = tail call i32 @llvm.smax.i32(i32 %m, i32 %spec.select)
  %_0.i7 = tail call i32 @llvm.smin.i32(i32 %m, i32 %spec.select)
  %_199 = icmp slt i32 %b, 0
  %hi.sroa.0.0 = select i1 %_199, i32 %_0.i7, i32 %_0.i8
  %_23 = icmp sgt i32 %a, %b
  %_0.i6 = zext i1 %_23 to i32
  %_26 = icmp slt i32 %a, -4
  %_24 = select i1 %_26, i32 2, i32 0
  %_29.not = icmp sgt i32 %a, %b
  %_27 = select i1 %_29.not, i32 0, i32 4
  %_21 = or disjoint i32 %_24, %_0.i6
  %_20 = or disjoint i32 %_21, %_27
  %_0 = xor i32 %_20, %hi.sroa.0.0
  ret i32 %_0
}

; kernels::ops_compare
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels11ops_compare(i32 noundef %a, i32 noundef %b, i32 noundef %x, i32 noundef %y) unnamed_addr #4 !guid !262 {
start:
  %0 = xor i32 %b, %a
  %_6 = icmp uge i32 %a, %b
  %_7 = icmp sle i32 %x, %y
  %_5 = or i1 %_6, %_7
  %_0.i4 = mul i32 %0, 3
  %spec.select6 = select i1 %_5, i32 %_0.i4, i32 %0
  %_10 = icmp sge i32 %x, %y
  %_11 = icmp ult i32 %a, 9
  %_9 = or i1 %_11, %_10
  %_0.i5 = tail call i32 @llvm.fshl.i32(i32 %spec.select6, i32 %spec.select6, i32 5)
  %r.sroa.0.1 = select i1 %_9, i32 %_0.i5, i32 %_0.i4
  %_14 = icmp uge i32 %b, %a
  %_13 = xor i1 %_14, %_7
  %1 = xor i32 %r.sroa.0.1, 85
  %spec.select = select i1 %_13, i32 %1, i32 %r.sroa.0.1
  ret i32 %spec.select
}

; kernels::ops_inplace
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels11ops_inplace(i32 noundef %a, i32 noundef %b) unnamed_addr #4 !guid !263 {
start:
  %_0.i2 = add i32 %b, %a
  %_0.i3 = mul i32 %b, 6
  %m = and i32 %_0.i3, %_0.i2
  %_0.i1 = add i32 %_0.i2, %b
  %_0.i4 = tail call noundef i32 @llvm.fshl.i32(i32 %a, i32 %a, i32 %a)
  %_6 = xor i32 %m, %_0.i4
  %_0 = xor i32 %_6, %_0.i1
  ret i32 %_0
}

; kernels::qr_rounds_a
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels11qr_rounds_a(i32 noundef %0, i32 noundef %1, i32 noundef %2, i32 noundef %3, i32 noundef %n) unnamed_addr #5 !guid !264 {
start:
  %_0.i.i.i3.not = icmp eq i32 %n, 0
  br i1 %_0.i.i.i3.not, label %bb6, label %bb5

bb5:                                              ; preds = %start, %bb5
  %a.sroa.0.08 = phi i32 [ %_0.i13.i, %bb5 ], [ %0, %start ]
  %b.sroa.0.07 = phi i32 [ %_0.i19.i, %bb5 ], [ %1, %start ]
  %c.sroa.0.06 = phi i32 [ %_0.i12.i, %bb5 ], [ %2, %start ]
  %d.sroa.0.05 = phi i32 [ %_0.i18.i, %bb5 ], [ %3, %start ]
  %iter.sroa.0.04 = phi i32 [ %spec.select, %bb5 ], [ 0, %start ]
  %spec.select = add nuw i32 %iter.sroa.0.04, 1
  %_0.i15.i = add i32 %a.sroa.0.08, %b.sroa.0.07
  %_7.i = xor i32 %_0.i15.i, %d.sroa.0.05
  %_0.i16.i = tail call noundef i32 @llvm.fshl.i32(i32 %_7.i, i32 %_7.i, i32 16)
  %_0.i14.i = add i32 %_0.i16.i, %c.sroa.0.06
  %_10.i = xor i32 %_0.i14.i, %b.sroa.0.07
  %_0.i17.i = tail call noundef i32 @llvm.fshl.i32(i32 %_10.i, i32 %_10.i, i32 12)
  %_0.i13.i = add i32 %_0.i17.i, %_0.i15.i
  %_13.i = xor i32 %_0.i13.i, %_0.i16.i
  %_0.i18.i = tail call noundef i32 @llvm.fshl.i32(i32 %_13.i, i32 %_13.i, i32 8)
  %_0.i12.i = add i32 %_0.i18.i, %_0.i14.i
  %_16.i = xor i32 %_0.i12.i, %_0.i17.i
  %_0.i19.i = tail call noundef i32 @llvm.fshl.i32(i32 %_16.i, i32 %_16.i, i32 7)
  %exitcond.not = icmp eq i32 %spec.select, %n
  br i1 %exitcond.not, label %bb6, label %bb5

bb6:                                              ; preds = %bb5, %start
  %a.sroa.0.0.lcssa = phi i32 [ %0, %start ], [ %_0.i13.i, %bb5 ]
  ret i32 %a.sroa.0.0.lcssa
}

; kernels::ops_branches
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels12ops_branches(i32 noundef %0, i32 noundef %b, i32 noundef %c) unnamed_addr #4 !guid !265 {
start:
  %_5 = icmp ugt i32 %0, %b
  br i1 %_5, label %bb1, label %bb7

bb7:                                              ; preds = %start
  %_9 = icmp ugt i32 %b, %c
  br i1 %_9, label %bb8, label %bb10

bb1:                                              ; preds = %start
  %_0.i9 = mul i32 %b, %0
  %_7 = and i32 %c, 1
  %1 = icmp eq i32 %_7, 0
  br i1 %1, label %bb3, label %bb4

bb10:                                             ; preds = %bb7
  %_0.i10 = add i32 %0, -7
  br label %bb13

bb8:                                              ; preds = %bb7
  %_0.i8 = add i32 %c, %0
  br label %bb13

bb13:                                             ; preds = %bb3, %bb4, %bb10, %bb8
  %r.sroa.0.0 = phi i32 [ %2, %bb3 ], [ %_0.i11, %bb4 ], [ %_0.i8, %bb8 ], [ %_0.i10, %bb10 ]
  %_12 = icmp ugt i32 %c, 100
  %spec.select = select i1 %_12, i32 %0, i32 %b
  %_0 = xor i32 %r.sroa.0.0, %spec.select
  ret i32 %_0

bb3:                                              ; preds = %bb1
  %2 = xor i32 %_0.i9, %c
  br label %bb13

bb4:                                              ; preds = %bb1
  %_0.i11 = tail call noundef i32 @llvm.fshl.i32(i32 %_0.i9, i32 %_0.i9, i32 3)
  br label %bb13
}

; kernels::ops_unsigned
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels12ops_unsigned(i32 noundef %a, i32 noundef %b, i32 noundef %n) unnamed_addr #4 !guid !266 {
start:
  %_0.i6 = tail call noundef i32 @llvm.fshl.i32(i32 %a, i32 %a, i32 %n)
  %_7 = xor i32 %n, 5
  %_0.i = tail call noundef i32 @llvm.fshr.i32(i32 %b, i32 %b, i32 %_7)
  %r = xor i32 %_0.i, %_0.i6
  %_9 = icmp ugt i32 %a, %b
  %_0.i8 = tail call i32 @llvm.umin.i32(i32 %r, i32 %b)
  %_0.i7 = tail call i32 @llvm.umax.i32(i32 %r, i32 %a)
  %x.sroa.0.0 = select i1 %_9, i32 %_0.i8, i32 %_0.i7
  %_13 = icmp ule i32 %a, %b
  %_0.i5 = zext i1 %_13 to i32
  %_0.i2 = add i32 %x.sroa.0.0, %_0.i5
  %_16 = icmp ugt i32 %b, 6
  %_14 = select i1 %_16, i32 8, i32 0
  %_19.not = icmp ult i32 %a, %n
  %_17 = select i1 %_19.not, i32 0, i32 16
  %_10 = or disjoint i32 %_17, %_14
  %_0 = xor i32 %_10, %_0.i2
  ret i32 %_0
}

; kernels::refused_call
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels12refused_call(i32 noundef %crc) unnamed_addr #4 !guid !267 {
start:
; call kernels::crc32_step_set
  %_2 = tail call fastcc noundef i32 @_RNvCs9CuNn8IFgV9_7kernels14crc32_step_set(i32 noundef %crc) #30
  %_4 = xor i32 %crc, -1
; call kernels::crc32_step_set
  %_3 = tail call fastcc noundef i32 @_RNvCs9CuNn8IFgV9_7kernels14crc32_step_set(i32 noundef %_4) #30
  %_0 = xor i32 %_3, %_2
  ret i32 %_0
}

; kernels::refused_load
; Function Attrs: noinline nounwind
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels12refused_load(ptr noalias nofree noundef readonly align 4 captures(none) dereferenceable(64) %s, i32 noundef %i) unnamed_addr #6 !guid !268 {
start:
  %_6 = lshr i32 %i, 27
  %_7 = icmp sgt i32 %i, -1
  br i1 %_7, label %bb1, label %panic

bb1:                                              ; preds = %start
  %_3 = load i32, ptr %s, align 4, !noundef !46
  %0 = getelementptr inbounds nuw [4 x i8], ptr %s, i32 %_6
  %_4 = load i32, ptr %0, align 4, !noundef !46
  %_0 = xor i32 %_4, %_3
  ret i32 %_0

panic:                                            ; preds = %start
; call core::panicking::panic_bounds_check
  tail call void @_RNvNtCsfdHVUBLYipf_4core9panicking18panic_bounds_check(i32 noundef %_6, i32 noundef 16, ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16) @alloc_b22210309b7da9207b50cf39040ae3e9) #31
  unreachable
}

; kernels::refused_loop
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels12refused_loop(i32 noundef %0, i32 noundef %data, i32 noundef %n) unnamed_addr #5 !guid !269 {
start:
  %_0.i.i.i5.not = icmp eq i32 %n, 0
  br i1 %_0.i.i.i5.not, label %bb6, label %bb5

bb5:                                              ; preds = %start, %bb5
  %crc.sroa.0.07 = phi i32 [ %_0.sroa.0.0.i, %bb5 ], [ %0, %start ]
  %iter.sroa.0.06 = phi i32 [ %spec.select, %bb5 ], [ 0, %start ]
  %spec.select = add nuw i32 %iter.sroa.0.06, 1
  %_15 = and i32 %iter.sroa.0.06, 31
  %_14 = lshr i32 %data, %_15
  %shifted.i = lshr i32 %crc.sroa.0.07, 1
  %_4.i4 = xor i32 %_14, %crc.sroa.0.07
  %_4.i = trunc i32 %_4.i4 to i1
  %1 = xor i32 %shifted.i, -306674912
  %_0.sroa.0.0.i = select i1 %_4.i, i32 %1, i32 %shifted.i
  %exitcond.not = icmp eq i32 %spec.select, %n
  br i1 %exitcond.not, label %bb6, label %bb5

bb6:                                              ; preds = %bb5, %start
  %crc.sroa.0.0.lcssa = phi i32 [ %0, %start ], [ %_0.sroa.0.0.i, %bb5 ]
  ret i32 %crc.sroa.0.0.lcssa
}

; kernels::refused_wide
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels12refused_wide(i32 noundef %a, i32 noundef %b) unnamed_addr #4 !guid !270 {
start:
  %0 = icmp eq i32 %a, -2147483648
  %1 = icmp eq i32 %b, -2147483648
  %or.cond.i = and i1 %0, %1
  br i1 %or.cond.i, label %_RNvNtCs9CuNn8IFgV9_7kernels5quant37saturating_rounding_doubling_high_mul.exit, label %bb3.i

bb3.i:                                            ; preds = %start
  %_0.i1.i = sext i32 %a to i64
  %_0.i.i = sext i32 %b to i64
  %ab.i = mul nsw i64 %_0.i.i, %_0.i1.i
  %_7.i = icmp sgt i64 %ab.i, -1
  %..i = select i1 %_7.i, i64 1073741824, i64 -1073741823
  %_9.i = add nsw i64 %..i, %ab.i
  %_8.i = sdiv i64 %_9.i, 2147483648
  %2 = trunc i64 %_8.i to i32
  br label %_RNvNtCs9CuNn8IFgV9_7kernels5quant37saturating_rounding_doubling_high_mul.exit

_RNvNtCs9CuNn8IFgV9_7kernels5quant37saturating_rounding_doubling_high_mul.exit: ; preds = %start, %bb3.i
  %_0.sroa.0.0.i = phi i32 [ %2, %bb3.i ], [ 2147483647, %start ]
  ret i32 %_0.sroa.0.0.i
}

; kernels::ops_join_loop
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels13ops_join_loop(i32 noundef %a, i32 noundef %b, i32 noundef %n) unnamed_addr #5 !guid !271 {
start:
  %_4 = and i32 %a, 1
  %0 = icmp eq i32 %_4, 0
  br i1 %0, label %bb1, label %bb8

bb1:                                              ; preds = %start
  %_0.i18 = mul i32 %b, %a
  %_0.i19 = tail call noundef i32 @llvm.fshl.i32(i32 %b, i32 %b, i32 9)
  %t = xor i32 %_0.i18, %_0.i19
  %_0.i17 = mul i32 %t, -1640531527
  %_0.i20 = tail call i32 @llvm.fshl.i32(i32 %_0.i17, i32 %_0.i17, i32 27)
  %_0.i16 = mul i32 %t, %a
  %_0.i12 = add i32 %_0.i20, %_0.i16
  %_12 = lshr i32 %_0.i20, 3
  %1 = xor i32 %_0.i12, %_12
  br label %bb14.preheader

bb8:                                              ; preds = %start
  %_14 = xor i32 %b, %a
  %_0.i15 = mul i32 %_14, -2048144789
  %_0.i21 = tail call noundef i32 @llvm.fshl.i32(i32 %_0.i15, i32 %_0.i15, i32 13)
  %_0.i14 = mul i32 %_0.i21, -1028477387
  %_18 = lshr i32 %_0.i15, 16
  %_0.i13 = mul i32 %_0.i14, %b
  %2 = xor i32 %_18, %_0.i13
  %3 = xor i32 %2, %_0.i14
  br label %bb14.preheader

bb14.preheader:                                   ; preds = %bb8, %bb1
  %x.sroa.0.1.ph = phi i32 [ %3, %bb8 ], [ %1, %bb1 ]
  br label %bb14

bb14:                                             ; preds = %bb14.preheader, %bb14
  %x.sroa.0.1 = phi i32 [ %_0.i22, %bb14 ], [ %x.sroa.0.1.ph, %bb14.preheader ]
  %i.sroa.0.0 = phi i32 [ %_0.i10, %bb14 ], [ 0, %bb14.preheader ]
  %_0.i11 = add i32 %x.sroa.0.1, %b
  %_0.i22 = tail call noundef i32 @llvm.fshl.i32(i32 %_0.i11, i32 %_0.i11, i32 3)
  %_0.i10 = add nuw i32 %i.sroa.0.0, 1
  %_24 = icmp uge i32 %_0.i10, %n
  %_26 = icmp ult i32 %_0.i22, %b
  %or.cond = or i1 %_24, %_26
  br i1 %or.cond, label %bb21, label %bb14

bb21:                                             ; preds = %bb14
  %_0 = xor i32 %_0.i22, %_0.i10
  ret i32 %_0
}

; kernels::refused_float
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef float @_RNvCs9CuNn8IFgV9_7kernels13refused_float(float noundef %x) unnamed_addr #4 !guid !272 {
start:
  %_2 = fmul float %x, 1.500000e+00
  %_0 = fadd float %_2, 2.500000e-01
  ret float %_0
}

; kernels::refused_stale
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels13refused_stale(i32 noundef %0, i32 noundef %1, i32 noundef %n) unnamed_addr #5 !guid !273 {
start:
  %_0.i.i.i6.not = icmp eq i32 %n, 0
  br i1 %_0.i.i.i6.not, label %bb6, label %bb5

bb5:                                              ; preds = %start, %bb5
  %x.sroa.0.09 = phi i32 [ %_0.i, %bb5 ], [ %0, %start ]
  %y.sroa.0.08 = phi i32 [ %2, %bb5 ], [ %1, %start ]
  %iter.sroa.0.07 = phi i32 [ %spec.select, %bb5 ], [ 0, %start ]
  %spec.select = add nuw i32 %iter.sroa.0.07, 1
  %t = lshr i32 %x.sroa.0.09, 3
  %_0.i = add i32 %x.sroa.0.09, %y.sroa.0.08
  %2 = xor i32 %t, %y.sroa.0.08
  %exitcond.not = icmp eq i32 %spec.select, %n
  br i1 %exitcond.not, label %bb6, label %bb5

bb6:                                              ; preds = %bb5, %start
  %y.sroa.0.0.lcssa = phi i32 [ %1, %start ], [ %2, %bb5 ]
  %x.sroa.0.0.lcssa = phi i32 [ %0, %start ], [ %_0.i, %bb5 ]
  %_0 = xor i32 %x.sroa.0.0.lcssa, %y.sroa.0.0.lcssa
  ret i32 %_0
}

; kernels::crc32_step_set
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define internal fastcc noundef i32 @_RNvCs9CuNn8IFgV9_7kernels14crc32_step_set(i32 noundef %crc) unnamed_addr #4 !guid !274 {
start:
  %shifted.i = lshr i32 %crc, 1
  %_5.i = trunc i32 %crc to i1
  %0 = xor i32 %shifted.i, -306674912
  %_0.sroa.0.0.i = select i1 %_5.i, i32 %shifted.i, i32 %0
  ret i32 %_0.sroa.0.0.i
}

; kernels::qr
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(argmem: write)
define dso_local void @_RNvCs9CuNn8IFgV9_7kernels2qr(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([16 x i8]) align 4 captures(none) dereferenceable(16) initializes((0, 16)) %_0, i32 noundef %a, i32 noundef %b, i32 noundef %c, i32 noundef %d) unnamed_addr #7 !guid !275 {
start:
  %_0.i15.i = add i32 %b, %a
  %_7.i = xor i32 %d, %_0.i15.i
  %_0.i16.i = tail call noundef i32 @llvm.fshl.i32(i32 %_7.i, i32 %_7.i, i32 16)
  %_0.i14.i = add i32 %_0.i16.i, %c
  %_10.i = xor i32 %_0.i14.i, %b
  %_0.i17.i = tail call noundef i32 @llvm.fshl.i32(i32 %_10.i, i32 %_10.i, i32 12)
  %_0.i13.i = add i32 %_0.i17.i, %_0.i15.i
  %_13.i = xor i32 %_0.i13.i, %_0.i16.i
  %_0.i18.i = tail call noundef i32 @llvm.fshl.i32(i32 %_13.i, i32 %_13.i, i32 8)
  %_0.i12.i = add i32 %_0.i18.i, %_0.i14.i
  %_16.i = xor i32 %_0.i12.i, %_0.i17.i
  %_0.i19.i = tail call noundef i32 @llvm.fshl.i32(i32 %_16.i, i32 %_16.i, i32 7)
  store i32 %_0.i13.i, ptr %_0, align 4, !alias.scope !276
  %0 = getelementptr inbounds nuw i8, ptr %_0, i32 4
  store i32 %_0.i19.i, ptr %0, align 4, !alias.scope !276
  %1 = getelementptr inbounds nuw i8, ptr %_0, i32 8
  store i32 %_0.i12.i, ptr %1, align 4, !alias.scope !276
  %2 = getelementptr inbounds nuw i8, ptr %_0, i32 12
  store i32 %_0.i18.i, ptr %2, align 4, !alias.scope !276
  ret void
}

; kernels::qr_a
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels4qr_a(i32 noundef %a, i32 noundef %b, i32 noundef %c, i32 noundef %d) unnamed_addr #4 !guid !279 {
start:
  %_0.i15.i = add i32 %b, %a
  %_7.i = xor i32 %d, %_0.i15.i
  %_0.i16.i = tail call noundef i32 @llvm.fshl.i32(i32 %_7.i, i32 %_7.i, i32 16)
  %_0.i14.i = add i32 %_0.i16.i, %c
  %_10.i = xor i32 %_0.i14.i, %b
  %_0.i17.i = tail call noundef i32 @llvm.fshl.i32(i32 %_10.i, i32 %_10.i, i32 12)
  %_0.i13.i = add i32 %_0.i17.i, %_0.i15.i
  ret i32 %_0.i13.i
}

; kernels::qr_b
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels4qr_b(i32 noundef %a, i32 noundef %b, i32 noundef %c, i32 noundef %d) unnamed_addr #4 !guid !280 {
start:
  %_0.i15.i = add i32 %b, %a
  %_7.i = xor i32 %d, %_0.i15.i
  %_0.i16.i = tail call noundef i32 @llvm.fshl.i32(i32 %_7.i, i32 %_7.i, i32 16)
  %_0.i14.i = add i32 %_0.i16.i, %c
  %_10.i = xor i32 %_0.i14.i, %b
  %_0.i17.i = tail call noundef i32 @llvm.fshl.i32(i32 %_10.i, i32 %_10.i, i32 12)
  %_0.i13.i = add i32 %_0.i17.i, %_0.i15.i
  %_13.i = xor i32 %_0.i13.i, %_0.i16.i
  %_0.i18.i = tail call noundef i32 @llvm.fshl.i32(i32 %_13.i, i32 %_13.i, i32 8)
  %_0.i12.i = add i32 %_0.i18.i, %_0.i14.i
  %_16.i = xor i32 %_0.i12.i, %_0.i17.i
  %_0.i19.i = tail call noundef i32 @llvm.fshl.i32(i32 %_16.i, i32 %_16.i, i32 7)
  ret i32 %_0.i19.i
}

; kernels::qr_c
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels4qr_c(i32 noundef %a, i32 noundef %b, i32 noundef %c, i32 noundef %d) unnamed_addr #4 !guid !281 {
start:
  %_0.i15.i = add i32 %b, %a
  %_7.i = xor i32 %d, %_0.i15.i
  %_0.i16.i = tail call noundef i32 @llvm.fshl.i32(i32 %_7.i, i32 %_7.i, i32 16)
  %_0.i14.i = add i32 %_0.i16.i, %c
  %_10.i = xor i32 %_0.i14.i, %b
  %_0.i17.i = tail call noundef i32 @llvm.fshl.i32(i32 %_10.i, i32 %_10.i, i32 12)
  %_0.i13.i = add i32 %_0.i17.i, %_0.i15.i
  %_13.i = xor i32 %_0.i13.i, %_0.i16.i
  %_0.i18.i = tail call noundef i32 @llvm.fshl.i32(i32 %_13.i, i32 %_13.i, i32 8)
  %_0.i12.i = add i32 %_0.i18.i, %_0.i14.i
  ret i32 %_0.i12.i
}

; kernels::qr_d
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels4qr_d(i32 noundef %a, i32 noundef %b, i32 noundef %c, i32 noundef %d) unnamed_addr #4 !guid !282 {
start:
  %_0.i15.i = add i32 %b, %a
  %_7.i = xor i32 %d, %_0.i15.i
  %_0.i16.i = tail call noundef i32 @llvm.fshl.i32(i32 %_7.i, i32 %_7.i, i32 16)
  %_0.i14.i = add i32 %_0.i16.i, %c
  %_10.i = xor i32 %_0.i14.i, %b
  %_0.i17.i = tail call noundef i32 @llvm.fshl.i32(i32 %_10.i, i32 %_10.i, i32 12)
  %_0.i13.i = add i32 %_0.i17.i, %_0.i15.i
  %_13.i = xor i32 %_0.i13.i, %_0.i16.i
  %_0.i18.i = tail call noundef i32 @llvm.fshl.i32(i32 %_13.i, i32 %_13.i, i32 8)
  ret i32 %_0.i18.i
}

; kernels::ops_loop
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels8ops_loop(i32 noundef %0, i32 noundef %1, i32 noundef %n) unnamed_addr #5 !guid !283 {
start:
  br label %bb1

bb1:                                              ; preds = %bb1, %start
  %i.sroa.0.0 = phi i32 [ 0, %start ], [ %_0.i11, %bb1 ]
  %b.sroa.0.0 = phi i32 [ %1, %start ], [ %2, %bb1 ]
  %a.sroa.0.0 = phi i32 [ %0, %start ], [ %_0.i12, %bb1 ]
  %_6 = xor i32 %b.sroa.0.0, -1640531527
  %_0.i12 = sub i32 %a.sroa.0.0, %_6
  %_0.i13 = tail call noundef i32 @llvm.fshr.i32(i32 %b.sroa.0.0, i32 %b.sroa.0.0, i32 %_0.i12)
  %2 = xor i32 %_0.i13, %_0.i12
  %_0.i11 = add nuw i32 %i.sroa.0.0, 1
  %_12 = icmp ult i32 %_0.i12, %2
  %_15 = icmp ult i32 %_0.i11, %n
  %or.cond = and i1 %_15, %_12
  br i1 %or.cond, label %bb1, label %bb9

bb9:                                              ; preds = %bb1
  %_0.i10 = add i32 %2, %_0.i12
  %_0 = xor i32 %_0.i10, %_0.i11
  ret i32 %_0
}

; kernels::ops_sext
; Function Attrs: mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels8ops_sext(i1 noundef zeroext %b, i8 noundef signext %c, i32 noundef %x) unnamed_addr #4 !guid !284 {
start:
  %_0.i1.neg = sext i1 %b to i32
  %_0.i2 = sext i8 %c to i32
  %_0.i = mul i32 %x, %_0.i2
  %_0 = xor i32 %_0.i, %_0.i1.neg
  ret i32 %_0
}

; kernels::ops_loops
; Function Attrs: nofree noinline norecurse nosync nounwind memory(none)
define dso_local noundef i32 @_RNvCs9CuNn8IFgV9_7kernels9ops_loops(i32 noundef %a, i32 noundef %0, i32 noundef %n) unnamed_addr #5 !guid !285 {
start:
  %_4 = and i32 %a, 1
  %1 = icmp eq i32 %_4, 0
  br i1 %1, label %bb3.preheader, label %bb10

bb3.preheader:                                    ; preds = %start
  %_0.i.i.i41.not = icmp eq i32 %n, 0
  br i1 %_0.i.i.i41.not, label %bb18, label %bb6

bb10:                                             ; preds = %start
  %_15 = lshr i32 %n, 1
  %_0.i.i.i1938.not = icmp eq i32 %_15, 0
  br i1 %_0.i.i.i1938.not, label %bb18, label %bb14.lr.ph

bb14.lr.ph:                                       ; preds = %bb10
  %_0.i12 = mul i32 %0, 5
  br label %bb14

bb6:                                              ; preds = %bb3.preheader, %bb6
  %x.sroa.0.043 = phi i32 [ %_0.i15, %bb6 ], [ %a, %bb3.preheader ]
  %iter.sroa.0.042 = phi i32 [ %spec.select, %bb6 ], [ 0, %bb3.preheader ]
  %spec.select = add nuw i32 %iter.sroa.0.042, 1
  %_0.i11 = add i32 %x.sroa.0.043, %0
  %_0.i15 = tail call noundef i32 @llvm.fshl.i32(i32 %_0.i11, i32 %_0.i11, i32 1)
  %exitcond52.not = icmp eq i32 %spec.select, %n
  br i1 %exitcond52.not, label %bb18, label %bb6

bb18:                                             ; preds = %bb14, %bb6, %bb10, %bb3.preheader
  %x.sroa.0.1 = phi i32 [ %_0.i15, %bb6 ], [ %a, %bb3.preheader ], [ %a, %bb10 ], [ %_0.i13, %bb14 ]
  %_24 = and i32 %n, 7
  %_0.i.i.i2745.not = icmp eq i32 %_24, 0
  br i1 %_0.i.i.i2745.not, label %bb23, label %bb22

bb14:                                             ; preds = %bb14.lr.ph, %bb14
  %x.sroa.0.240 = phi i32 [ %a, %bb14.lr.ph ], [ %_0.i13, %bb14 ]
  %iter1.sroa.0.039 = phi i32 [ 0, %bb14.lr.ph ], [ %spec.select33, %bb14 ]
  %spec.select33 = add nuw nsw i32 %iter1.sroa.0.039, 1
  %2 = xor i32 %x.sroa.0.240, %_0.i12
  %_0.i13 = add i32 %2, -3
  %exitcond.not = icmp eq i32 %spec.select33, %_15
  br i1 %exitcond.not, label %bb18, label %bb14

bb22:                                             ; preds = %bb18, %bb22
  %b.sroa.0.048 = phi i32 [ %_0.i14, %bb22 ], [ %0, %bb18 ]
  %x.sroa.0.347 = phi i32 [ %3, %bb22 ], [ %x.sroa.0.1, %bb18 ]
  %iter2.sroa.0.046 = phi i32 [ %spec.select35, %bb22 ], [ 0, %bb18 ]
  %spec.select35 = add nuw nsw i32 %iter2.sroa.0.046, 1
  %_0.i14 = sub i32 %b.sroa.0.048, %x.sroa.0.347
  %3 = xor i32 %x.sroa.0.347, 40503
  %exitcond53.not = icmp eq i32 %spec.select35, %_24
  br i1 %exitcond53.not, label %bb23, label %bb22

bb23:                                             ; preds = %bb22, %bb18
  %x.sroa.0.3.lcssa = phi i32 [ %x.sroa.0.1, %bb18 ], [ %3, %bb22 ]
  %b.sroa.0.0.lcssa = phi i32 [ %0, %bb18 ], [ %_0.i14, %bb22 ]
  %_0 = xor i32 %b.sroa.0.0.lcssa, %x.sroa.0.3.lcssa
  ret i32 %_0
}

; <kernels::quant::Requant>::per_channel
; Function Attrs: nounwind
define dso_local void @_RNvMNtCs9CuNn8IFgV9_7kernels5quantNtB2_7Requant11per_channel(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([12 x i8]) align 4 captures(none) dereferenceable(12) %_0, float noundef %input_scale, ptr noalias nofree noundef nonnull readonly align 4 captures(address, read_provenance) %weight_scales.0, i32 noundef range(i32 0, 536870912) %weight_scales.1, float noundef %output_scale) unnamed_addr #1 !guid !286 {
start:
  %vector.i.i.i.i = alloca [12 x i8], align 4
  %_8 = alloca [16 x i8], align 4
  %so = alloca [8 x i8], align 8
  %si = alloca [8 x i8], align 8
  %_0.i1 = fpext float %input_scale to double
  %_0.i = fpext float %output_scale to double
  call void @llvm.lifetime.start.p0(ptr nonnull %si)
  store double %_0.i1, ptr %si, align 8
  call void @llvm.lifetime.start.p0(ptr nonnull %so)
  store double %_0.i, ptr %so, align 8
  call void @llvm.lifetime.start.p0(ptr nonnull %_8)
  %_6.i.i = getelementptr inbounds nuw [4 x i8], ptr %weight_scales.0, i32 %weight_scales.1
  store ptr %weight_scales.0, ptr %_8, align 4, !alias.scope !287, !noalias !290
  %0 = getelementptr inbounds nuw i8, ptr %_8, i32 4
  store ptr %_6.i.i, ptr %0, align 4, !alias.scope !287, !noalias !290
  %1 = getelementptr inbounds nuw i8, ptr %_8, i32 8
  store ptr %si, ptr %1, align 4, !alias.scope !287, !noalias !290
  %2 = getelementptr inbounds nuw i8, ptr %_8, i32 12
  store ptr %so, ptr %2, align 4, !alias.scope !287, !noalias !290
  call void @llvm.lifetime.start.p0(ptr nonnull %vector.i.i.i.i), !noalias !293
  %_32.0.i.i.i.i.i.i = shl nuw i32 %weight_scales.1, 3
  %_37.not.i.i.i.i.i.i = icmp samesign ugt i32 %weight_scales.1, 268435455
  br i1 %_37.not.i.i.i.i.i.i, label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i.i.i.i, label %bb15.i.i.i.i.i.i, !prof !306

bb15.i.i.i.i.i.i:                                 ; preds = %start
  %3 = icmp eq i32 %weight_scales.1, 0
  br i1 %3, label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i.i.i.i, label %bb3.i.i.i.i.i.i

bb3.i.i.i.i.i.i:                                  ; preds = %bb15.i.i.i.i.i.i
; call __rustc::__rust_no_alloc_shim_is_unstable_v2
  call void @_RNvCs5WqGp7zLRnA_7___rustc35___rust_no_alloc_shim_is_unstable_v2() #30, !noalias !307
; call __rustc::__rust_alloc
  %4 = call noundef align 4 ptr @_RNvCs5WqGp7zLRnA_7___rustc12___rust_alloc(i32 noundef range(i32 0, -2147483648) %_32.0.i.i.i.i.i.i, i32 noundef range(i32 1, -2147483647) 4) #30, !noalias !307
  %5 = icmp eq ptr %4, null
  br i1 %5, label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i.i.i.i, label %bb10.i.i.i.i.i.i

bb10.i.i.i.i.i.i:                                 ; preds = %bb3.i.i.i.i.i.i
  %6 = ptrtoint ptr %4 to i32
  br label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i.i.i.i

_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i.i.i.i: ; preds = %bb10.i.i.i.i.i.i, %bb3.i.i.i.i.i.i, %bb15.i.i.i.i.i.i, %start
  %_4.sroa.13.0.i.i.i.i.i = phi i32 [ %6, %bb10.i.i.i.i.i.i ], [ %_32.0.i.i.i.i.i.i, %bb3.i.i.i.i.i.i ], [ undef, %start ], [ 4, %bb15.i.i.i.i.i.i ]
  %_4.sroa.7.0.i.i.i.i.i = phi i32 [ %weight_scales.1, %bb10.i.i.i.i.i.i ], [ 4, %bb3.i.i.i.i.i.i ], [ 0, %start ], [ 0, %bb15.i.i.i.i.i.i ]
  %_4.sroa.0.0.i.i.i.i.i = phi i1 [ false, %bb10.i.i.i.i.i.i ], [ true, %bb3.i.i.i.i.i.i ], [ true, %start ], [ false, %bb15.i.i.i.i.i.i ]
  br i1 %_4.sroa.0.0.i.i.i.i.i, label %bb3.i.i.i.i.i, label %_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtBc_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1o_7Requant11per_channel0ENtNtNtBa_6traits8iterator8Iterator7collectINtNtCs2EW9f0pCjTn_5alloc3vec3VecB1S_EEB1q_.exit, !prof !51

bb3.i.i.i.i.i:                                    ; preds = %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i.i.i.i
; call alloc::raw_vec::handle_error
  call void @_RNvNtCs2EW9f0pCjTn_5alloc7raw_vec12handle_error(i32 noundef %_4.sroa.7.0.i.i.i.i.i, i32 %_4.sroa.13.0.i.i.i.i.i) #31, !noalias !293
  unreachable

_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtBc_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1o_7Requant11per_channel0ENtNtNtBa_6traits8iterator8Iterator7collectINtNtCs2EW9f0pCjTn_5alloc3vec3VecB1S_EEB1q_.exit: ; preds = %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i.i.i.i
  %7 = inttoptr i32 %_4.sroa.13.0.i.i.i.i.i to ptr
  %_7.i.i.i.i.i = icmp samesign ule i32 %weight_scales.1, %_4.sroa.7.0.i.i.i.i.i
  call void @llvm.assume(i1 %_7.i.i.i.i.i)
  store i32 %_4.sroa.7.0.i.i.i.i.i, ptr %vector.i.i.i.i, align 4, !noalias !293
  %8 = getelementptr inbounds nuw i8, ptr %vector.i.i.i.i, i32 4
  store ptr %7, ptr %8, align 4, !noalias !293
  %9 = getelementptr inbounds nuw i8, ptr %vector.i.i.i.i, i32 8
  store i32 0, ptr %9, align 4, !noalias !293
; call <alloc::vec::Vec<kernels::quant::Requant>>::extend_trusted::<core::iter::adapters::map::Map<core::slice::iter::Iter<f32>, <kernels::quant::Requant>::per_channel::{closure#0}>>
  call void @_RINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB1K_5slice4iter4IterfENCNvMBI_BG_11per_channel0EEBK_(ptr noalias nofree noundef align 4 dereferenceable(12) %vector.i.i.i.i, ptr noalias nofree noundef nonnull readonly align 4 captures(address) dereferenceable(16) %_8) #30, !noalias !310
  call void @llvm.memcpy.p0.p0.i32(ptr noundef nonnull align 4 dereferenceable(12) %_0, ptr noundef nonnull align 4 dereferenceable(12) %vector.i.i.i.i, i32 12, i1 false), !noalias !311
  call void @llvm.lifetime.end.p0(ptr nonnull %vector.i.i.i.i), !noalias !293
  call void @llvm.lifetime.end.p0(ptr nonnull %_8)
  call void @llvm.lifetime.end.p0(ptr nonnull %so)
  call void @llvm.lifetime.end.p0(ptr nonnull %si)
  ret void
}

; <kernels::quant::Requant>::from_real
; Function Attrs: nounwind
define dso_local { i32, i32 } @_RNvMNtCs9CuNn8IFgV9_7kernels5quantNtB2_7Requant9from_real(double noundef %real) unnamed_addr #1 !guid !312 {
start:
; call kernels::quant::quantize_multiplier
  %0 = tail call { i32, i32 } @_RNvNtCs9CuNn8IFgV9_7kernels5quant19quantize_multiplier(double noundef %real) #30
  ret { i32, i32 } %0
}

; <alloc::raw_vec::RawVecInner>::finish_grow
; Function Attrs: cold nounwind
define dso_local void @_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner11finish_growCs9CuNn8IFgV9_7kernels(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([12 x i8]) align 4 captures(none) dereferenceable(12) initializes((0, 8)) %_0, ptr noalias nofree noundef readonly align 4 captures(none) dereferenceable(8) %self, i32 noundef %cap, i32 noundef range(i32 1, -2147483647) %elem_layout.0, i32 noundef %elem_layout.1) unnamed_addr #2 !guid !313 {
start:
  %0 = tail call { i32, i1 } @llvm.umul.with.overflow.i32(i32 %elem_layout.1, i32 %cap)
  %_32.0 = extractvalue { i32, i1 } %0, 0
  %_32.1 = extractvalue { i32, i1 } %0, 1
  %_39 = sub nuw i32 -2147483648, %elem_layout.0
  %_37.not = icmp ugt i32 %_32.0, %_39
  %or.cond = select i1 %_32.1, i1 true, i1 %_37.not, !prof !306
  br i1 %or.cond, label %bb14, label %bb12, !prof !306

bb12:                                             ; preds = %start
  %1 = icmp eq i32 %elem_layout.1, 0
  br i1 %1, label %_RNvMs5_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner14current_memoryCs9CuNn8IFgV9_7kernels.exit, label %bb1.i

bb1.i:                                            ; preds = %bb12
  %self1.i = load i32, ptr %self, align 4, !range !50, !alias.scope !314, !noalias !317, !noundef !46
  %2 = icmp eq i32 %self1.i, 0
  br i1 %2, label %_RNvMs5_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner14current_memoryCs9CuNn8IFgV9_7kernels.exit, label %bb4.i

bb4.i:                                            ; preds = %bb1.i
  %alloc_size.i = mul nuw i32 %self1.i, %elem_layout.1
  %3 = getelementptr inbounds nuw i8, ptr %self, i32 4
  %self3.i = load ptr, ptr %3, align 4, !alias.scope !314, !noalias !317, !nonnull !46, !noundef !46
  br label %_RNvMs5_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner14current_memoryCs9CuNn8IFgV9_7kernels.exit

_RNvMs5_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner14current_memoryCs9CuNn8IFgV9_7kernels.exit: ; preds = %bb12, %bb1.i, %bb4.i
  %_10.sroa.8.0 = phi i32 [ %alloc_size.i, %bb4.i ], [ undef, %bb1.i ], [ undef, %bb12 ]
  %_10.sroa.5.0 = phi i32 [ %elem_layout.0, %bb4.i ], [ 0, %bb1.i ], [ 0, %bb12 ]
  %_10.sroa.0.0 = phi ptr [ %self3.i, %bb4.i ], [ undef, %bb1.i ], [ undef, %bb12 ]
  %.not = icmp eq i32 %_10.sroa.5.0, 0
  br i1 %.not, label %bb5, label %bb3

bb14:                                             ; preds = %start
  %4 = getelementptr inbounds nuw i8, ptr %_0, i32 4
  store i32 0, ptr %4, align 4
  br label %bb8

bb3:                                              ; preds = %_RNvMs5_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner14current_memoryCs9CuNn8IFgV9_7kernels.exit
  call void @llvm.assume(i1 true) [ "nonnull"(ptr %_10.sroa.0.0) ]
  %cond = icmp eq i32 %_10.sroa.5.0, %elem_layout.0
  tail call void @llvm.assume(i1 %cond)
  %cond.i.i = icmp uge i32 %_32.0, %_10.sroa.8.0
  tail call void @llvm.assume(i1 %cond.i.i)
; call __rustc::__rust_realloc
  %raw_ptr.i.i = tail call noundef ptr @_RNvCs5WqGp7zLRnA_7___rustc14___rust_realloc(ptr noundef nonnull %_10.sroa.0.0, i32 noundef %_10.sroa.8.0, i32 noundef range(i32 1, -2147483647) %_10.sroa.5.0, i32 noundef range(i32 0, -2147483648) %_32.0) #30
  br label %bb7

bb5:                                              ; preds = %_RNvMs5_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner14current_memoryCs9CuNn8IFgV9_7kernels.exit
  %5 = icmp eq i32 %_32.0, 0
  br i1 %5, label %bb2.i.i13, label %bb1.i.i11

bb2.i.i13:                                        ; preds = %bb5
  %self3.i.i = inttoptr i32 %elem_layout.0 to ptr
  br label %bb7

bb1.i.i11:                                        ; preds = %bb5
; call __rustc::__rust_no_alloc_shim_is_unstable_v2
  tail call void @_RNvCs5WqGp7zLRnA_7___rustc35___rust_no_alloc_shim_is_unstable_v2() #30
; call __rustc::__rust_alloc
  %6 = tail call noundef ptr @_RNvCs5WqGp7zLRnA_7___rustc12___rust_alloc(i32 noundef range(i32 0, -2147483648) %_32.0, i32 noundef range(i32 1, -2147483647) %elem_layout.0) #30
  br label %bb7

bb7:                                              ; preds = %bb1.i.i11, %bb2.i.i13, %bb3
  %_0.sroa.0.0.i.i.pn = phi ptr [ %raw_ptr.i.i, %bb3 ], [ %6, %bb1.i.i11 ], [ %self3.i.i, %bb2.i.i13 ]
  %_0.sroa.6.0.i.i.pn = phi i32 [ %_32.0, %bb3 ], [ %_32.0, %bb1.i.i11 ], [ 0, %bb2.i.i13 ]
  %7 = icmp eq ptr %_0.sroa.0.0.i.i.pn, null
  %8 = getelementptr inbounds nuw i8, ptr %_0, i32 4
  %9 = getelementptr inbounds nuw i8, ptr %_0, i32 8
  br i1 %7, label %bb18, label %bb19

bb18:                                             ; preds = %bb7
  store i32 %elem_layout.0, ptr %8, align 4
  store i32 %_32.0, ptr %9, align 4
  br label %bb8

bb19:                                             ; preds = %bb7
  store ptr %_0.sroa.0.0.i.i.pn, ptr %8, align 4
  store i32 %_0.sroa.6.0.i.i.pn, ptr %9, align 4
  br label %bb8

bb8:                                              ; preds = %bb19, %bb18, %bb14
  %.sink = phi i32 [ 0, %bb19 ], [ 1, %bb18 ], [ 1, %bb14 ]
  store i32 %.sink, ptr %_0, align 4
  ret void
}

; <alloc::raw_vec::RawVecInner>::grow_amortized
; Function Attrs: nounwind
define dso_local { i32, i32 } @_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner14grow_amortizedCs9CuNn8IFgV9_7kernels(ptr noalias nofree noundef align 4 captures(none) dereferenceable(8) %self, i32 noundef %len, i32 noundef %additional, i32 noundef range(i32 1, -2147483647) %elem_layout.0, i32 noundef %elem_layout.1) unnamed_addr #1 !guid !319 {
start:
  %self3 = alloca [12 x i8], align 4
  %0 = icmp eq i32 %elem_layout.1, 0
  br i1 %0, label %bb6, label %bb2, !prof !169

bb2:                                              ; preds = %start
  %_25.0 = add i32 %additional, %len
  %_25.1 = icmp ult i32 %_25.0, %len
  br i1 %_25.1, label %bb6, label %bb9

bb6:                                              ; preds = %bb2, %start, %bb18, %bb19
  %_0.sroa.5.0 = phi i32 [ undef, %bb19 ], [ undef, %start ], [ %e.1, %bb18 ], [ undef, %bb2 ]
  %_0.sroa.0.0 = phi i32 [ -1, %bb19 ], [ 0, %start ], [ %e.0, %bb18 ], [ 0, %bb2 ]
  %1 = insertvalue { i32, i32 } poison, i32 %_0.sroa.0.0, 0
  %2 = insertvalue { i32, i32 } %1, i32 %_0.sroa.5.0, 1
  ret { i32, i32 } %2

bb9:                                              ; preds = %bb2
  %self5 = load i32, ptr %self, align 4, !range !50, !noundef !46
  %v16 = shl nuw i32 %self5, 1
  %cap = tail call i32 @llvm.umax.i32(i32 %v16, i32 %_25.0)
  %3 = icmp eq i32 %elem_layout.1, 1
  %_36 = icmp ult i32 %elem_layout.1, 1025
  %. = select i1 %_36, i32 4, i32 1
  %v1.sroa.0.0 = select i1 %3, i32 8, i32 %.
  %cap7 = tail call i32 @llvm.umax.i32(i32 %v1.sroa.0.0, i32 %cap)
  call void @llvm.lifetime.start.p0(ptr nonnull %self3)
; call <alloc::raw_vec::RawVecInner>::finish_grow
  call void @_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner11finish_growCs9CuNn8IFgV9_7kernels(ptr noalias nofree noundef sret([12 x i8]) align 4 captures(none) dereferenceable(12) %self3, ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(8) %self, i32 noundef %cap7, i32 noundef %elem_layout.0, i32 noundef %elem_layout.1) #30
  %_37 = load i32, ptr %self3, align 4, !range !175, !noundef !46
  %4 = trunc nuw i32 %_37 to i1
  %5 = getelementptr inbounds nuw i8, ptr %self3, i32 4
  br i1 %4, label %bb18, label %bb19

bb18:                                             ; preds = %bb9
  %e.0 = load i32, ptr %5, align 4, !range !176, !noundef !46
  %6 = getelementptr inbounds nuw i8, ptr %self3, i32 8
  %e.1 = load i32, ptr %6, align 4
  call void @llvm.lifetime.end.p0(ptr nonnull %self3)
  br label %bb6

bb19:                                             ; preds = %bb9
  %v.0 = load ptr, ptr %5, align 4, !nonnull !46, !noundef !46
  call void @llvm.lifetime.end.p0(ptr nonnull %self3)
  %7 = getelementptr inbounds nuw i8, ptr %self, i32 4
  store ptr %v.0, ptr %7, align 4
  %8 = icmp sgt i32 %cap7, -1
  tail call void @llvm.assume(i1 %8)
  store i32 %cap7, ptr %self, align 4
  br label %bb6
}

; <alloc::raw_vec::RawVecInner>::try_allocate_in
; Function Attrs: nounwind
define dso_local void @_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([12 x i8]) align 4 captures(none) dereferenceable(12) initializes((0, 8)) %_0, i32 noundef %capacity, i1 noundef zeroext %init, i32 noundef range(i32 1, -2147483647) %elem_layout.0, i32 noundef %elem_layout.1) unnamed_addr #1 !guid !320 {
start:
  %0 = tail call { i32, i1 } @llvm.umul.with.overflow.i32(i32 %elem_layout.1, i32 %capacity)
  %_32.0 = extractvalue { i32, i1 } %0, 0
  %_32.1 = extractvalue { i32, i1 } %0, 1
  %_39 = sub nuw i32 -2147483648, %elem_layout.0
  %_37.not = icmp ugt i32 %_32.0, %_39
  %or.cond = select i1 %_32.1, i1 true, i1 %_37.not, !prof !306
  br i1 %or.cond, label %bb17, label %bb15, !prof !306

bb15:                                             ; preds = %start
  %1 = icmp eq i32 %_32.0, 0
  br i1 %1, label %bb2, label %bb3

bb17:                                             ; preds = %start
  %2 = getelementptr inbounds nuw i8, ptr %_0, i32 4
  store i32 0, ptr %2, align 4
  br label %bb11

bb2:                                              ; preds = %bb15
  %_42 = inttoptr i32 %elem_layout.0 to ptr
  %3 = getelementptr inbounds nuw i8, ptr %_0, i32 4
  store i32 0, ptr %3, align 4
  %4 = getelementptr inbounds nuw i8, ptr %_0, i32 8
  store ptr %_42, ptr %4, align 4
  br label %bb11

bb3:                                              ; preds = %bb15
; call __rustc::__rust_no_alloc_shim_is_unstable_v2
  tail call void @_RNvCs5WqGp7zLRnA_7___rustc35___rust_no_alloc_shim_is_unstable_v2() #30
  br i1 %init, label %bb4, label %bb1.i.i

bb11:                                             ; preds = %bb9, %bb17, %bb10, %bb2
  %.sink = phi i32 [ 1, %bb9 ], [ 1, %bb17 ], [ 0, %bb10 ], [ 0, %bb2 ]
  store i32 %.sink, ptr %_0, align 4
  ret void

bb4:                                              ; preds = %bb3
; call __rustc::__rust_alloc_zeroed
  %5 = tail call noundef ptr @_RNvCs5WqGp7zLRnA_7___rustc19___rust_alloc_zeroed(i32 noundef range(i32 1, -2147483648) %_32.0, i32 noundef range(i32 1, -2147483647) %elem_layout.0) #30
  br label %bb8

bb1.i.i:                                          ; preds = %bb3
; call __rustc::__rust_alloc
  %6 = tail call noundef ptr @_RNvCs5WqGp7zLRnA_7___rustc12___rust_alloc(i32 noundef range(i32 0, -2147483648) %_32.0, i32 noundef range(i32 1, -2147483647) %elem_layout.0) #30
  br label %bb8

bb8:                                              ; preds = %bb4, %bb1.i.i
  %.pn4 = phi ptr [ %5, %bb4 ], [ %6, %bb1.i.i ]
  %7 = icmp eq ptr %.pn4, null
  br i1 %7, label %bb9, label %bb10

bb9:                                              ; preds = %bb8
  %8 = getelementptr inbounds nuw i8, ptr %_0, i32 4
  store i32 %elem_layout.0, ptr %8, align 4
  %9 = getelementptr inbounds nuw i8, ptr %_0, i32 8
  store i32 %_32.0, ptr %9, align 4
  br label %bb11

bb10:                                             ; preds = %bb8
  %10 = icmp sgt i32 %capacity, -1
  tail call void @llvm.assume(i1 %10)
  %11 = getelementptr inbounds nuw i8, ptr %_0, i32 4
  store i32 %capacity, ptr %11, align 4
  %12 = getelementptr inbounds nuw i8, ptr %_0, i32 8
  store ptr %.pn4, ptr %12, align 4
  br label %bb11
}

; <alloc::vec::Vec<kernels::quant::Requant>>::reserve
; Function Attrs: nounwind
define dso_local void @_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE7reserveBI_(ptr noalias nofree noundef align 4 captures(none) dereferenceable(12) %self, i32 noundef %additional) unnamed_addr #1 !guid !321 {
start:
  %0 = getelementptr inbounds nuw i8, ptr %self, i32 8
  %len = load i32, ptr %0, align 4, !noundef !46
  %self2 = load i32, ptr %self, align 4, !range !50, !noundef !46
  %_9 = sub i32 %self2, %len
  %_7 = icmp ugt i32 %additional, %_9
  br i1 %_7, label %bb1, label %bb2, !prof !51

bb2:                                              ; preds = %bb1, %start
  ret void

bb1:                                              ; preds = %start
; call <alloc::raw_vec::RawVecInner<_>>::reserve::do_reserve_and_handle::<alloc::alloc::Global>
  tail call void @_RINvNvMs5_NtCs2EW9f0pCjTn_5alloc7raw_vecINtB8_11RawVecInnerpE7reserve21do_reserve_and_handleNtNtBa_5alloc6GlobalECs9CuNn8IFgV9_7kernels(ptr noalias nofree noundef align 4 dereferenceable(8) %self, i32 noundef %len, i32 noundef %additional, i32 noundef 4, i32 noundef 8) #30
  br label %bb2
}

; <alloc::vec::Vec<u8>>::reserve
; Function Attrs: nounwind
define dso_local void @_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels(ptr noalias nofree noundef align 4 captures(none) dereferenceable(12) %self, i32 noundef %additional) unnamed_addr #1 !guid !322 {
start:
  %0 = getelementptr inbounds nuw i8, ptr %self, i32 8
  %len = load i32, ptr %0, align 4, !noundef !46
  %self2 = load i32, ptr %self, align 4, !range !50, !noundef !46
  %_9 = sub i32 %self2, %len
  %_7 = icmp ugt i32 %additional, %_9
  br i1 %_7, label %bb1, label %bb2, !prof !51

bb2:                                              ; preds = %bb1, %start
  ret void

bb1:                                              ; preds = %start
; call <alloc::raw_vec::RawVecInner<_>>::reserve::do_reserve_and_handle::<alloc::alloc::Global>
  tail call void @_RINvNvMs5_NtCs2EW9f0pCjTn_5alloc7raw_vecINtB8_11RawVecInnerpE7reserve21do_reserve_and_handleNtNtBa_5alloc6GlobalECs9CuNn8IFgV9_7kernels(ptr noalias nofree noundef align 4 dereferenceable(8) %self, i32 noundef %len, i32 noundef %additional, i32 noundef 1, i32 noundef 1) #30
  br label %bb2
}

; kernels::q16::sqrt_round
; Function Attrs: nofree norecurse nosync nounwind memory(argmem: write)
define dso_local void @_RNvNtCs9CuNn8IFgV9_7kernels3q1610sqrt_round(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([16 x i8]) align 8 captures(none) dereferenceable(16) %_0, i128 noundef %v) unnamed_addr #8 !guid !323 {
start:
  br label %bb1.i

bb1.i:                                            ; preds = %bb1.i, %start
  %bit.sroa.0.0.i = phi i128 [ 85070591730234615865843651857942052864, %start ], [ %0, %bb1.i ]
  %_3.i = icmp ugt i128 %bit.sroa.0.0.i, %v
  %0 = lshr i128 %bit.sroa.0.0.i, 2
  br i1 %_3.i, label %bb1.i, label %bb4.preheader.i

bb4.preheader.i:                                  ; preds = %bb1.i
  %1 = icmp eq i128 %bit.sroa.0.0.i, 0
  br i1 %1, label %_RNvNtCs9CuNn8IFgV9_7kernels3q165isqrt.exit, label %bb5.i

bb5.i:                                            ; preds = %bb4.preheader.i, %bb5.i
  %v.sroa.0.012.i = phi i128 [ %v.sroa.0.1.i, %bb5.i ], [ %v, %bb4.preheader.i ]
  %bit.sroa.0.111.i = phi i128 [ %5, %bb5.i ], [ %bit.sroa.0.0.i, %bb4.preheader.i ]
  %storemerge910.i = phi i128 [ %storemerge.i, %bb5.i ], [ 0, %bb4.preheader.i ]
  %_9.i = add i128 %storemerge910.i, %bit.sroa.0.111.i
  %_7.not.i = icmp ult i128 %v.sroa.0.012.i, %_9.i
  %2 = lshr i128 %storemerge910.i, 1
  %3 = select i1 %_7.not.i, i128 0, i128 %bit.sroa.0.111.i
  %storemerge.i = add nuw i128 %3, %2
  %4 = select i1 %_7.not.i, i128 0, i128 %_9.i
  %v.sroa.0.1.i = sub nuw i128 %v.sroa.0.012.i, %4
  %5 = lshr i128 %bit.sroa.0.111.i, 2
  %6 = icmp eq i128 %5, 0
  br i1 %6, label %_RNvNtCs9CuNn8IFgV9_7kernels3q165isqrt.exit, label %bb5.i

_RNvNtCs9CuNn8IFgV9_7kernels3q165isqrt.exit:      ; preds = %bb5.i, %bb4.preheader.i
  %storemerge9.lcssa.i = phi i128 [ 0, %bb4.preheader.i ], [ %storemerge.i, %bb5.i ]
  %_5 = mul i128 %storemerge9.lcssa.i, %storemerge9.lcssa.i
  %_4 = sub i128 %v, %_5
  %_3 = icmp ugt i128 %_4, %storemerge9.lcssa.i
  %7 = zext i1 %_3 to i128
  %storemerge = add i128 %storemerge9.lcssa.i, %7
  store i128 %storemerge, ptr %_0, align 8
  ret void
}

; kernels::q16::wrap_angle
; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs9CuNn8IFgV9_7kernels3q1610wrap_angle(i32 noundef %a) unnamed_addr #9 !guid !324 {
start:
  %_0.i = sext i32 %a to i64
  %_8 = add nsw i64 %_0.i, 205887
  %q.i = sdiv i64 %_8, 411774
  %0 = mul i64 %q.i, 411774
  %_9.i.decomposed = sub i64 %_8, %0
  %_9.i.lobit = ashr i64 %_9.i.decomposed, 63
  %spec.select = add nsw i64 %_9.i.lobit, %q.i
  %1 = trunc nsw i64 %spec.select to i32
  %2 = mul nsw i32 %1, -411774
  %_0 = add i32 %2, %a
  ret i32 %_0
}

; kernels::q16::add
; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: write)
define dso_local void @_RNvNtCs9CuNn8IFgV9_7kernels3q163add(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([8 x i8]) align 4 captures(none) dereferenceable(8) initializes((0, 1)) %_0, i32 noundef %a, i32 noundef %b) unnamed_addr #0 !guid !325 {
start:
  %0 = tail call { i32, i1 } @llvm.sadd.with.overflow.i32(i32 %a, i32 %b)
  %_5.1.i = extractvalue { i32, i1 } %0, 1
  br i1 %_5.1.i, label %bb2.i, label %bb3.i

bb3.i:                                            ; preds = %start
  %_5.0.i = extractvalue { i32, i1 } %0, 0
  %1 = getelementptr inbounds nuw i8, ptr %_0, i32 4
  store i32 %_5.0.i, ptr %1, align 4, !alias.scope !326
  br label %_RINvMNtCsfdHVUBLYipf_4core6optionINtB3_6OptionlE5ok_orNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorEBU_.exit

bb2.i:                                            ; preds = %start
  %2 = getelementptr inbounds nuw i8, ptr %_0, i32 1
  store i8 0, ptr %2, align 1, !alias.scope !326
  br label %_RINvMNtCsfdHVUBLYipf_4core6optionINtB3_6OptionlE5ok_orNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorEBU_.exit

_RINvMNtCsfdHVUBLYipf_4core6optionINtB3_6OptionlE5ok_orNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorEBU_.exit: ; preds = %bb3.i, %bb2.i
  %storemerge.i = phi i8 [ 1, %bb2.i ], [ 0, %bb3.i ]
  store i8 %storemerge.i, ptr %_0, align 4, !alias.scope !326
  ret void
}

; kernels::q16::div
; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: write)
define dso_local void @_RNvNtCs9CuNn8IFgV9_7kernels3q163div(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([8 x i8]) align 4 captures(none) dereferenceable(8) initializes((0, 1)) %_0, i32 noundef %a, i32 noundef %b) unnamed_addr #0 !guid !329 {
start:
  %0 = icmp eq i32 %b, 0
  br i1 %0, label %bb7.critedge, label %bb2.i

bb2.i:                                            ; preds = %start
  %1 = sext i32 %a to i128
  %_5 = shl nsw i128 %1, 16
  %_3.i = icmp slt i32 %b, 0
  %2 = sub nsw i128 0, %_5
  %3 = tail call i32 @llvm.abs.i32(i32 %b, i1 false)
  %d2.sroa.3.0.i = zext i32 %3 to i128
  %n1.sroa.3.0.i = select i1 %_3.i, i128 %2, i128 %_5
  %q.i.i = sdiv i128 %n1.sroa.3.0.i, %d2.sroa.3.0.i
  %4 = mul i128 %q.i.i, %d2.sroa.3.0.i
  %_9.i.i.decomposed = sub i128 %n1.sroa.3.0.i, %4
  %_8.i.i = icmp slt i128 %_9.i.i.decomposed, 0
  %_9.i.lobit.i = ashr i128 %_9.i.i.decomposed, 127
  %.sroa.0.0.i = add nsw i128 %_9.i.lobit.i, %q.i.i
  %5 = select i1 %_8.i.i, i128 %d2.sroa.3.0.i, i128 0
  %storemerge.i28.i = add nsw i128 %_9.i.i.decomposed, %5
  %_15.i = sub nsw i128 %d2.sroa.3.0.i, %storemerge.i28.i
  %_14.not.i = icmp sge i128 %storemerge.i28.i, %_15.i
  %6 = zext i1 %_14.not.i to i128
  %_13.sroa.0.0.i = add nsw i128 %.sroa.0.0.i, %6
  %7 = add nsw i128 %_13.sroa.0.0.i, -2147483648
  %or.cond.i = icmp ult i128 %7, -4294967296
  br i1 %or.cond.i, label %bb2.i2.i, label %bb3.i1.i

bb7.critedge:                                     ; preds = %start
  %8 = getelementptr inbounds nuw i8, ptr %_0, i32 1
  store i8 1, ptr %8, align 1, !alias.scope !330
  br label %bb10

bb2.i2.i:                                         ; preds = %bb2.i
  %9 = getelementptr inbounds nuw i8, ptr %_0, i32 1
  store i8 0, ptr %9, align 1, !alias.scope !333, !noalias !338
  br label %bb10

bb3.i1.i:                                         ; preds = %bb2.i
  %_4.i.i = trunc nsw i128 %_13.sroa.0.0.i to i32
  %10 = getelementptr inbounds nuw i8, ptr %_0, i32 4
  store i32 %_4.i.i, ptr %10, align 4, !alias.scope !333, !noalias !338
  br label %bb10

bb10:                                             ; preds = %bb3.i1.i, %bb2.i2.i, %bb7.critedge
  %storemerge = phi i8 [ 1, %bb7.critedge ], [ 0, %bb3.i1.i ], [ 1, %bb2.i2.i ]
  store i8 %storemerge, ptr %_0, align 4
  ret void
}

; kernels::q16::mul
; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: write)
define dso_local void @_RNvNtCs9CuNn8IFgV9_7kernels3q163mul(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([8 x i8]) align 4 captures(none) dereferenceable(8) initializes((0, 1)) %_0, i32 noundef %a, i32 noundef %b) unnamed_addr #0 !guid !340 {
start:
  %0 = sext i32 %a to i128
  %1 = sext i32 %b to i128
  %_4 = mul nsw i128 %1, %0
  %_3.i = ashr i128 %_4, 16
  %_51.i = lshr i128 %_4, 15
  %_4.i = and i128 %_51.i, 1
  %2 = add nsw i128 %_4.i, %_3.i
  %3 = add nsw i128 %2, -2147483648
  %or.cond.i = icmp ult i128 %3, -4294967296
  br i1 %or.cond.i, label %bb2.i2.i, label %bb3.i1.i

bb2.i2.i:                                         ; preds = %start
  %4 = getelementptr inbounds nuw i8, ptr %_0, i32 1
  store i8 0, ptr %4, align 1, !alias.scope !341, !noalias !346
  br label %_RNvNtCs9CuNn8IFgV9_7kernels3q166narrow.exit

bb3.i1.i:                                         ; preds = %start
  %_4.i.i = trunc nsw i128 %2 to i32
  %5 = getelementptr inbounds nuw i8, ptr %_0, i32 4
  store i32 %_4.i.i, ptr %5, align 4, !alias.scope !341, !noalias !346
  br label %_RNvNtCs9CuNn8IFgV9_7kernels3q166narrow.exit

_RNvNtCs9CuNn8IFgV9_7kernels3q166narrow.exit:     ; preds = %bb2.i2.i, %bb3.i1.i
  %storemerge.i.i = phi i8 [ 0, %bb3.i1.i ], [ 1, %bb2.i2.i ]
  store i8 %storemerge.i.i, ptr %_0, align 4, !alias.scope !341, !noalias !346
  ret void
}

; kernels::q16::sub
; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: write)
define dso_local void @_RNvNtCs9CuNn8IFgV9_7kernels3q163sub(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([8 x i8]) align 4 captures(none) dereferenceable(8) initializes((0, 1)) %_0, i32 noundef %a, i32 noundef %b) unnamed_addr #0 !guid !348 {
start:
  %0 = tail call { i32, i1 } @llvm.ssub.with.overflow.i32(i32 %a, i32 %b)
  %_5.1.i = extractvalue { i32, i1 } %0, 1
  br i1 %_5.1.i, label %bb2.i, label %bb3.i

bb3.i:                                            ; preds = %start
  %_5.0.i = extractvalue { i32, i1 } %0, 0
  %1 = getelementptr inbounds nuw i8, ptr %_0, i32 4
  store i32 %_5.0.i, ptr %1, align 4, !alias.scope !349
  br label %_RINvMNtCsfdHVUBLYipf_4core6optionINtB3_6OptionlE5ok_orNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorEBU_.exit

bb2.i:                                            ; preds = %start
  %2 = getelementptr inbounds nuw i8, ptr %_0, i32 1
  store i8 0, ptr %2, align 1, !alias.scope !349
  br label %_RINvMNtCsfdHVUBLYipf_4core6optionINtB3_6OptionlE5ok_orNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorEBU_.exit

_RINvMNtCsfdHVUBLYipf_4core6optionINtB3_6OptionlE5ok_orNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorEBU_.exit: ; preds = %bb3.i, %bb2.i
  %storemerge.i = phi i8 [ 1, %bb2.i ], [ 0, %bb3.i ]
  store i8 %storemerge.i, ptr %_0, align 4, !alias.scope !349
  ret void
}

; kernels::q16::sqrt
; Function Attrs: nofree norecurse nosync nounwind memory(argmem: write)
define dso_local void @_RNvNtCs9CuNn8IFgV9_7kernels3q164sqrt(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([8 x i8]) align 4 captures(none) dereferenceable(8) %_0, i32 noundef %a) unnamed_addr #8 !guid !352 {
start:
  %_2.i = icmp slt i32 %a, 0
  br i1 %_2.i, label %bb6, label %bb5

bb6:                                              ; preds = %start
  %0 = getelementptr inbounds nuw i8, ptr %_0, i32 1
  store i8 2, ptr %0, align 1, !alias.scope !353
  br label %bb10

bb5:                                              ; preds = %start
  %_3.i = zext nneg i32 %a to i128
  %_10 = shl nuw nsw i128 %_3.i, 16
  br label %bb1.i.i

bb1.i.i:                                          ; preds = %bb1.i.i, %bb5
  %bit.sroa.0.0.i.i = phi i128 [ 85070591730234615865843651857942052864, %bb5 ], [ %1, %bb1.i.i ]
  %_3.i.i = icmp samesign ugt i128 %bit.sroa.0.0.i.i, %_10
  %1 = lshr i128 %bit.sroa.0.0.i.i, 2
  br i1 %_3.i.i, label %bb1.i.i, label %bb4.preheader.i.i

bb4.preheader.i.i:                                ; preds = %bb1.i.i
  %2 = icmp eq i128 %bit.sroa.0.0.i.i, 0
  br i1 %2, label %_RNvNtCs9CuNn8IFgV9_7kernels3q1610sqrt_round.exit, label %bb5.i.i

bb5.i.i:                                          ; preds = %bb4.preheader.i.i, %bb5.i.i
  %v.sroa.0.012.i.i = phi i128 [ %v.sroa.0.1.i.i, %bb5.i.i ], [ %_10, %bb4.preheader.i.i ]
  %bit.sroa.0.111.i.i = phi i128 [ %6, %bb5.i.i ], [ %bit.sroa.0.0.i.i, %bb4.preheader.i.i ]
  %storemerge910.i.i = phi i128 [ %storemerge.i.i, %bb5.i.i ], [ 0, %bb4.preheader.i.i ]
  %_9.i.i = add i128 %storemerge910.i.i, %bit.sroa.0.111.i.i
  %_7.not.i.i = icmp ult i128 %v.sroa.0.012.i.i, %_9.i.i
  %3 = lshr i128 %storemerge910.i.i, 1
  %4 = select i1 %_7.not.i.i, i128 0, i128 %bit.sroa.0.111.i.i
  %storemerge.i.i = add nuw i128 %4, %3
  %5 = select i1 %_7.not.i.i, i128 0, i128 %_9.i.i
  %v.sroa.0.1.i.i = sub nuw i128 %v.sroa.0.012.i.i, %5
  %6 = lshr i128 %bit.sroa.0.111.i.i, 2
  %7 = icmp eq i128 %6, 0
  br i1 %7, label %_RNvNtCs9CuNn8IFgV9_7kernels3q1610sqrt_round.exit, label %bb5.i.i

_RNvNtCs9CuNn8IFgV9_7kernels3q1610sqrt_round.exit: ; preds = %bb5.i.i, %bb4.preheader.i.i
  %storemerge9.lcssa.i.i = phi i128 [ 0, %bb4.preheader.i.i ], [ %storemerge.i.i, %bb5.i.i ]
  %_5.i = mul i128 %storemerge9.lcssa.i.i, %storemerge9.lcssa.i.i
  %_4.i = sub i128 %_10, %_5.i
  %_3.i6 = icmp ugt i128 %_4.i, %storemerge9.lcssa.i.i
  %8 = zext i1 %_3.i6 to i128
  %storemerge.i7 = add i128 %storemerge9.lcssa.i.i, %8
  %9 = add i128 %storemerge.i7, -2147483648
  %or.cond.i = icmp ult i128 %9, -4294967296
  br i1 %or.cond.i, label %bb2.i2.i, label %bb3.i1.i

bb2.i2.i:                                         ; preds = %_RNvNtCs9CuNn8IFgV9_7kernels3q1610sqrt_round.exit
  %10 = getelementptr inbounds nuw i8, ptr %_0, i32 1
  store i8 0, ptr %10, align 1, !alias.scope !356, !noalias !361
  br label %bb10

bb3.i1.i:                                         ; preds = %_RNvNtCs9CuNn8IFgV9_7kernels3q1610sqrt_round.exit
  %_4.i.i = trunc nsw i128 %storemerge.i7 to i32
  %11 = getelementptr inbounds nuw i8, ptr %_0, i32 4
  store i32 %_4.i.i, ptr %11, align 4, !alias.scope !356, !noalias !361
  br label %bb10

bb10:                                             ; preds = %bb3.i1.i, %bb2.i2.i, %bb6
  %storemerge = phi i8 [ 1, %bb6 ], [ 0, %bb3.i1.i ], [ 1, %bb2.i2.i ]
  store i8 %storemerge, ptr %_0, align 4
  ret void
}

; kernels::q16::narrow
; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: write)
define dso_local void @_RNvNtCs9CuNn8IFgV9_7kernels3q166narrow(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([8 x i8]) align 4 captures(none) dereferenceable(8) initializes((0, 1)) %_0, i128 noundef %v) unnamed_addr #0 !guid !363 {
start:
  %0 = add i128 %v, -2147483648
  %or.cond = icmp ult i128 %0, -4294967296
  br i1 %or.cond, label %bb2.i2, label %bb3.i1

bb2.i2:                                           ; preds = %start
  %1 = getelementptr inbounds nuw i8, ptr %_0, i32 1
  store i8 0, ptr %1, align 1, !alias.scope !364, !noalias !367
  br label %_RINvMNtCsfdHVUBLYipf_4core6resultINtB3_6ResultlNtNtNtB5_3num5error15TryFromIntErrorE7map_errNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorNCNvB1u_6narrow0EB1w_.exit

bb3.i1:                                           ; preds = %start
  %_4.i = trunc nsw i128 %v to i32
  %2 = getelementptr inbounds nuw i8, ptr %_0, i32 4
  store i32 %_4.i, ptr %2, align 4, !alias.scope !364, !noalias !367
  br label %_RINvMNtCsfdHVUBLYipf_4core6resultINtB3_6ResultlNtNtNtB5_3num5error15TryFromIntErrorE7map_errNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorNCNvB1u_6narrow0EB1w_.exit

_RINvMNtCsfdHVUBLYipf_4core6resultINtB3_6ResultlNtNtNtB5_3num5error15TryFromIntErrorE7map_errNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorNCNvB1u_6narrow0EB1w_.exit: ; preds = %bb2.i2, %bb3.i1
  %storemerge.i = phi i8 [ 0, %bb3.i1 ], [ 1, %bb2.i2 ]
  store i8 %storemerge.i, ptr %_0, align 4, !alias.scope !364, !noalias !367
  ret void
}

; kernels::q16::to_f64
; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(none)
define dso_local noundef double @_RNvNtCs9CuNn8IFgV9_7kernels3q166to_f64(i32 noundef %v) unnamed_addr #9 !guid !369 {
start:
  %_0.i = sitofp i32 %v to double
  %_0 = fmul nnan double %_0.i, f0x3EF0000000000000
  ret double %_0
}

; kernels::q16::round_div
; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: write)
define dso_local void @_RNvNtCs9CuNn8IFgV9_7kernels3q169round_div(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([24 x i8]) align 8 captures(none) dereferenceable(24) initializes((0, 1)) %_0, i128 noundef %n, i128 noundef %d) unnamed_addr #0 !guid !370 {
start:
  %0 = icmp eq i128 %d, 0
  br i1 %0, label %bb1, label %bb2

bb1:                                              ; preds = %start
  %1 = getelementptr inbounds nuw i8, ptr %_0, i32 1
  store i8 1, ptr %1, align 1
  br label %bb20

bb2:                                              ; preds = %start
  %_3 = icmp slt i128 %d, 0
  br i1 %_3, label %bb3, label %bb7

bb20:                                             ; preds = %bb13, %_RNvMs2_NtCsfdHVUBLYipf_4core3numn10rem_euclid.exit, %bb1
  %.sink = phi i8 [ 1, %bb13 ], [ 0, %_RNvMs2_NtCsfdHVUBLYipf_4core3numn10rem_euclid.exit ], [ 1, %bb1 ]
  store i8 %.sink, ptr %_0, align 8
  ret void

bb3:                                              ; preds = %bb2
  %2 = icmp eq i128 %n, -170141183460469231731687303715884105728
  %3 = sub nsw i128 0, %n
  %n1.sroa.3.1 = select i1 %2, i128 undef, i128 %3, !prof !51
  %4 = icmp eq i128 %d, -170141183460469231731687303715884105728
  %5 = sub nsw i128 0, %d
  %d2.sroa.3.1 = select i1 %4, i128 undef, i128 %5, !prof !51
  %.not35 = or i1 %2, %4
  br label %bb7

bb7:                                              ; preds = %bb2, %bb3
  %d2.sroa.3.0 = phi i128 [ %d2.sroa.3.1, %bb3 ], [ %d, %bb2 ]
  %n1.sroa.3.0 = phi i128 [ %n1.sroa.3.1, %bb3 ], [ %n, %bb2 ]
  %or.cond.not.i = phi i1 [ %.not35, %bb3 ], [ false, %bb2 ]
  %_6.sroa.9.0 = select i1 %or.cond.not.i, i128 undef, i128 %d2.sroa.3.0
  br i1 %or.cond.not.i, label %bb13, label %bb2.i19

bb13:                                             ; preds = %bb7
  %6 = getelementptr inbounds nuw i8, ptr %_0, i32 1
  store i8 0, ptr %6, align 1, !alias.scope !371
  br label %bb20

bb2.i19:                                          ; preds = %bb7
  %n1.sroa.3.0.frozen = freeze i128 %n1.sroa.3.0
  %_6.sroa.9.0.frozen = freeze i128 %_6.sroa.9.0
  %q.i = sdiv i128 %n1.sroa.3.0.frozen, %_6.sroa.9.0.frozen
  %7 = mul i128 %q.i, %_6.sroa.9.0.frozen
  %_9.i.decomposed = sub i128 %n1.sroa.3.0.frozen, %7
  %_8.i = icmp slt i128 %_9.i.decomposed, 0
  %_9.i.lobit = ashr i128 %_9.i.decomposed, 127
  %.sroa.0.0 = add i128 %q.i, %_9.i.lobit
  br i1 %_8.i, label %bb3.i29, label %_RNvMs2_NtCsfdHVUBLYipf_4core3numn10rem_euclid.exit

bb3.i29:                                          ; preds = %bb2.i19
  %rhs1.sroa.0.0.i = tail call i128 @llvm.abs.i128(i128 %_6.sroa.9.0, i1 false)
  %8 = add i128 %_9.i.decomposed, %rhs1.sroa.0.0.i
  br label %_RNvMs2_NtCsfdHVUBLYipf_4core3numn10rem_euclid.exit

_RNvMs2_NtCsfdHVUBLYipf_4core3numn10rem_euclid.exit: ; preds = %bb2.i19, %bb3.i29
  %storemerge.i28 = phi i128 [ %8, %bb3.i29 ], [ %_9.i.decomposed, %bb2.i19 ]
  %_15 = sub i128 %_6.sroa.9.0, %storemerge.i28
  %_14.not = icmp sge i128 %storemerge.i28, %_15
  %9 = zext i1 %_14.not to i128
  %_13.sroa.0.0 = add i128 %.sroa.0.0, %9
  %10 = getelementptr inbounds nuw i8, ptr %_0, i32 8
  store i128 %_13.sroa.0.0, ptr %10, align 8
  br label %bb20
}

; kernels::crc32::update_byte
; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs9CuNn8IFgV9_7kernels5crc3211update_byte(i32 noundef %0, i8 noundef zeroext %byte) unnamed_addr #9 !guid !374 {
start:
  %_10 = trunc i8 %byte to i1
  %shifted.i = lshr i32 %0, 1
  %_5.i = trunc i32 %0 to i1
  %_4.i = xor i1 %_5.i, %_10
  %1 = xor i32 %shifted.i, -306674912
  %_0.sroa.0.0.i = select i1 %_4.i, i32 %1, i32 %shifted.i
  %2 = and i8 %byte, 2
  %_10.1 = icmp ne i8 %2, 0
  %shifted.i.1 = lshr i32 %_0.sroa.0.0.i, 1
  %_5.i.1 = trunc i32 %_0.sroa.0.0.i to i1
  %_4.i.1 = xor i1 %_10.1, %_5.i.1
  %3 = xor i32 %shifted.i.1, -306674912
  %_0.sroa.0.0.i.1 = select i1 %_4.i.1, i32 %3, i32 %shifted.i.1
  %4 = and i8 %byte, 4
  %_10.2 = icmp ne i8 %4, 0
  %shifted.i.2 = lshr i32 %_0.sroa.0.0.i.1, 1
  %_5.i.2 = trunc i32 %_0.sroa.0.0.i.1 to i1
  %_4.i.2 = xor i1 %_10.2, %_5.i.2
  %5 = xor i32 %shifted.i.2, -306674912
  %_0.sroa.0.0.i.2 = select i1 %_4.i.2, i32 %5, i32 %shifted.i.2
  %6 = and i8 %byte, 8
  %_10.3 = icmp ne i8 %6, 0
  %shifted.i.3 = lshr i32 %_0.sroa.0.0.i.2, 1
  %_5.i.3 = trunc i32 %_0.sroa.0.0.i.2 to i1
  %_4.i.3 = xor i1 %_10.3, %_5.i.3
  %7 = xor i32 %shifted.i.3, -306674912
  %_0.sroa.0.0.i.3 = select i1 %_4.i.3, i32 %7, i32 %shifted.i.3
  %8 = and i8 %byte, 16
  %_10.4 = icmp ne i8 %8, 0
  %shifted.i.4 = lshr i32 %_0.sroa.0.0.i.3, 1
  %_5.i.4 = trunc i32 %_0.sroa.0.0.i.3 to i1
  %_4.i.4 = xor i1 %_10.4, %_5.i.4
  %9 = xor i32 %shifted.i.4, -306674912
  %_0.sroa.0.0.i.4 = select i1 %_4.i.4, i32 %9, i32 %shifted.i.4
  %10 = and i8 %byte, 32
  %_10.5 = icmp ne i8 %10, 0
  %shifted.i.5 = lshr i32 %_0.sroa.0.0.i.4, 1
  %_5.i.5 = trunc i32 %_0.sroa.0.0.i.4 to i1
  %_4.i.5 = xor i1 %_10.5, %_5.i.5
  %11 = xor i32 %shifted.i.5, -306674912
  %_0.sroa.0.0.i.5 = select i1 %_4.i.5, i32 %11, i32 %shifted.i.5
  %12 = and i8 %byte, 64
  %_10.6 = icmp ne i8 %12, 0
  %shifted.i.6 = lshr i32 %_0.sroa.0.0.i.5, 1
  %_5.i.6 = trunc i32 %_0.sroa.0.0.i.5 to i1
  %_4.i.6 = xor i1 %_10.6, %_5.i.6
  %13 = xor i32 %shifted.i.6, -306674912
  %_0.sroa.0.0.i.6 = select i1 %_4.i.6, i32 %13, i32 %shifted.i.6
  %_10.7 = icmp slt i8 %byte, 0
  %shifted.i.7 = lshr i32 %_0.sroa.0.0.i.6, 1
  %_5.i.7 = trunc i32 %_0.sroa.0.0.i.6 to i1
  %_4.i.7 = xor i1 %_10.7, %_5.i.7
  %14 = xor i32 %shifted.i.7, -306674912
  %_0.sroa.0.0.i.7 = select i1 %_4.i.7, i32 %14, i32 %shifted.i.7
  ret i32 %_0.sroa.0.0.i.7
}

; kernels::crc32::update_block
; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: read)
define dso_local noundef i32 @_RNvNtCs9CuNn8IFgV9_7kernels5crc3212update_block(i32 noundef %0, ptr noalias nofree noundef readonly captures(none) dereferenceable(8) %data) unnamed_addr #10 !guid !375 {
start:
  %_10 = load i8, ptr %data, align 1, !noundef !46
  %crc.tr.i = trunc i32 %0 to i8
  %_7.narrow.i = xor i8 %_10, %crc.tr.i
  %_6.i = zext i8 %_7.narrow.i to i32
  %1 = getelementptr inbounds nuw [4 x i8], ptr @_RNvNtCs9CuNn8IFgV9_7kernels5crc325TABLE, i32 %_6.i
  %_3.i = load i32, ptr %1, align 4, !noundef !46
  %_10.i = lshr i32 %0, 8
  %_0.i = xor i32 %_3.i, %_10.i
  %2 = getelementptr inbounds nuw i8, ptr %data, i32 1
  %_10.1 = load i8, ptr %2, align 1, !noundef !46
  %crc.tr.i.1 = trunc i32 %_0.i to i8
  %_7.narrow.i.1 = xor i8 %_10.1, %crc.tr.i.1
  %_6.i.1 = zext i8 %_7.narrow.i.1 to i32
  %3 = getelementptr inbounds nuw [4 x i8], ptr @_RNvNtCs9CuNn8IFgV9_7kernels5crc325TABLE, i32 %_6.i.1
  %_3.i.1 = load i32, ptr %3, align 4, !noundef !46
  %_10.i.1 = lshr i32 %_0.i, 8
  %_0.i.1 = xor i32 %_3.i.1, %_10.i.1
  %4 = getelementptr inbounds nuw i8, ptr %data, i32 2
  %_10.2 = load i8, ptr %4, align 1, !noundef !46
  %crc.tr.i.2 = trunc i32 %_0.i.1 to i8
  %_7.narrow.i.2 = xor i8 %_10.2, %crc.tr.i.2
  %_6.i.2 = zext i8 %_7.narrow.i.2 to i32
  %5 = getelementptr inbounds nuw [4 x i8], ptr @_RNvNtCs9CuNn8IFgV9_7kernels5crc325TABLE, i32 %_6.i.2
  %_3.i.2 = load i32, ptr %5, align 4, !noundef !46
  %_10.i.2 = lshr i32 %_0.i.1, 8
  %_0.i.2 = xor i32 %_3.i.2, %_10.i.2
  %6 = getelementptr inbounds nuw i8, ptr %data, i32 3
  %_10.3 = load i8, ptr %6, align 1, !noundef !46
  %crc.tr.i.3 = trunc i32 %_0.i.2 to i8
  %_7.narrow.i.3 = xor i8 %_10.3, %crc.tr.i.3
  %_6.i.3 = zext i8 %_7.narrow.i.3 to i32
  %7 = getelementptr inbounds nuw [4 x i8], ptr @_RNvNtCs9CuNn8IFgV9_7kernels5crc325TABLE, i32 %_6.i.3
  %_3.i.3 = load i32, ptr %7, align 4, !noundef !46
  %_10.i.3 = lshr i32 %_0.i.2, 8
  %_0.i.3 = xor i32 %_3.i.3, %_10.i.3
  %8 = getelementptr inbounds nuw i8, ptr %data, i32 4
  %_10.4 = load i8, ptr %8, align 1, !noundef !46
  %crc.tr.i.4 = trunc i32 %_0.i.3 to i8
  %_7.narrow.i.4 = xor i8 %_10.4, %crc.tr.i.4
  %_6.i.4 = zext i8 %_7.narrow.i.4 to i32
  %9 = getelementptr inbounds nuw [4 x i8], ptr @_RNvNtCs9CuNn8IFgV9_7kernels5crc325TABLE, i32 %_6.i.4
  %_3.i.4 = load i32, ptr %9, align 4, !noundef !46
  %_10.i.4 = lshr i32 %_0.i.3, 8
  %_0.i.4 = xor i32 %_3.i.4, %_10.i.4
  %10 = getelementptr inbounds nuw i8, ptr %data, i32 5
  %_10.5 = load i8, ptr %10, align 1, !noundef !46
  %crc.tr.i.5 = trunc i32 %_0.i.4 to i8
  %_7.narrow.i.5 = xor i8 %_10.5, %crc.tr.i.5
  %_6.i.5 = zext i8 %_7.narrow.i.5 to i32
  %11 = getelementptr inbounds nuw [4 x i8], ptr @_RNvNtCs9CuNn8IFgV9_7kernels5crc325TABLE, i32 %_6.i.5
  %_3.i.5 = load i32, ptr %11, align 4, !noundef !46
  %_10.i.5 = lshr i32 %_0.i.4, 8
  %_0.i.5 = xor i32 %_3.i.5, %_10.i.5
  %12 = getelementptr inbounds nuw i8, ptr %data, i32 6
  %_10.6 = load i8, ptr %12, align 1, !noundef !46
  %crc.tr.i.6 = trunc i32 %_0.i.5 to i8
  %_7.narrow.i.6 = xor i8 %_10.6, %crc.tr.i.6
  %_6.i.6 = zext i8 %_7.narrow.i.6 to i32
  %13 = getelementptr inbounds nuw [4 x i8], ptr @_RNvNtCs9CuNn8IFgV9_7kernels5crc325TABLE, i32 %_6.i.6
  %_3.i.6 = load i32, ptr %13, align 4, !noundef !46
  %_10.i.6 = lshr i32 %_0.i.5, 8
  %_0.i.6 = xor i32 %_3.i.6, %_10.i.6
  %14 = getelementptr inbounds nuw i8, ptr %data, i32 7
  %_10.7 = load i8, ptr %14, align 1, !noundef !46
  %crc.tr.i.7 = trunc i32 %_0.i.6 to i8
  %_7.narrow.i.7 = xor i8 %_10.7, %crc.tr.i.7
  %_6.i.7 = zext i8 %_7.narrow.i.7 to i32
  %15 = getelementptr inbounds nuw [4 x i8], ptr @_RNvNtCs9CuNn8IFgV9_7kernels5crc325TABLE, i32 %_6.i.7
  %_3.i.7 = load i32, ptr %15, align 4, !noundef !46
  %_10.i.7 = lshr i32 %_0.i.6, 8
  %_0.i.7 = xor i32 %_3.i.7, %_10.i.7
  ret i32 %_0.i.7
}

; kernels::crc32::checksum_table
; Function Attrs: nofree norecurse nosync nounwind memory(argmem: read, inaccessiblemem: read)
define dso_local noundef i32 @_RNvNtCs9CuNn8IFgV9_7kernels5crc3214checksum_table(ptr noalias nofree noundef nonnull readonly captures(none) %data.0, i32 noundef range(i32 0, -2147483648) %data.1) unnamed_addr #11 !guid !376 {
start:
  %0 = icmp samesign eq i32 %data.1, 0
  br i1 %0, label %_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterhENtNtNtNtBb_4iter6traits8iterator8Iterator4foldmNCNvNtCs9CuNn8IFgV9_7kernels5crc3214checksum_table0EB1J_.exit, label %bb8.i

bb8.i:                                            ; preds = %start, %bb8.i
  %i.sroa.0.0.i = phi i32 [ %_24.i, %bb8.i ], [ 0, %start ]
  %init.sroa.0.0.i = phi i32 [ %_0.i.i.i, %bb8.i ], [ -1, %start ]
  %_40.i = getelementptr inbounds nuw i8, ptr %data.0, i32 %i.sroa.0.0.i
  tail call void @llvm.experimental.noalias.scope.decl(metadata !377)
  %b.i.i = load i8, ptr %_40.i, align 1, !alias.scope !377, !noundef !46
  %crc.tr.i.i.i = trunc i32 %init.sroa.0.0.i to i8
  %_7.narrow.i.i.i = xor i8 %b.i.i, %crc.tr.i.i.i
  %_6.i.i.i = zext i8 %_7.narrow.i.i.i to i32
  %1 = getelementptr inbounds nuw [4 x i8], ptr @_RNvNtCs9CuNn8IFgV9_7kernels5crc325TABLE, i32 %_6.i.i.i
  %_3.i.i.i = load i32, ptr %1, align 4, !noalias !377, !noundef !46
  %_10.i.i.i = lshr i32 %init.sroa.0.0.i, 8
  %_0.i.i.i = xor i32 %_3.i.i.i, %_10.i.i.i
  %_24.i = add nuw nsw i32 %i.sroa.0.0.i, 1
  %_25.i = icmp eq i32 %_24.i, %data.1
  br i1 %_25.i, label %_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterhENtNtNtNtBb_4iter6traits8iterator8Iterator4foldmNCNvNtCs9CuNn8IFgV9_7kernels5crc3214checksum_table0EB1J_.exit.loopexit, label %bb8.i

_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterhENtNtNtNtBb_4iter6traits8iterator8Iterator4foldmNCNvNtCs9CuNn8IFgV9_7kernels5crc3214checksum_table0EB1J_.exit.loopexit: ; preds = %bb8.i
  %2 = xor i32 %_0.i.i.i, -1
  br label %_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterhENtNtNtNtBb_4iter6traits8iterator8Iterator4foldmNCNvNtCs9CuNn8IFgV9_7kernels5crc3214checksum_table0EB1J_.exit

_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterhENtNtNtNtBb_4iter6traits8iterator8Iterator4foldmNCNvNtCs9CuNn8IFgV9_7kernels5crc3214checksum_table0EB1J_.exit: ; preds = %_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterhENtNtNtNtBb_4iter6traits8iterator8Iterator4foldmNCNvNtCs9CuNn8IFgV9_7kernels5crc3214checksum_table0EB1J_.exit.loopexit, %start
  %_0.sroa.0.0.i = phi i32 [ 0, %start ], [ %2, %_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterhENtNtNtNtBb_4iter6traits8iterator8Iterator4foldmNCNvNtCs9CuNn8IFgV9_7kernels5crc3214checksum_table0EB1J_.exit.loopexit ]
  ret i32 %_0.sroa.0.0.i
}

; kernels::crc32::checksum
; Function Attrs: nofree norecurse nosync nounwind memory(argmem: read)
define dso_local noundef i32 @_RNvNtCs9CuNn8IFgV9_7kernels5crc328checksum(ptr noalias nofree noundef nonnull readonly captures(none) %data.0, i32 noundef range(i32 0, -2147483648) %data.1) unnamed_addr #12 !guid !380 {
start:
  %0 = icmp samesign eq i32 %data.1, 0
  br i1 %0, label %_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterhENtNtNtNtBb_4iter6traits8iterator8Iterator4foldmNCNvNtCs9CuNn8IFgV9_7kernels5crc328checksum0EB1J_.exit, label %bb8.i

bb8.i:                                            ; preds = %start, %bb8.i
  %i.sroa.0.0.i = phi i32 [ %_24.i, %bb8.i ], [ 0, %start ]
  %init.sroa.0.0.i = phi i32 [ %_0.sroa.0.0.i.7.i.i.i, %bb8.i ], [ -1, %start ]
  %_40.i = getelementptr inbounds nuw i8, ptr %data.0, i32 %i.sroa.0.0.i
  %b.i.i = load i8, ptr %_40.i, align 1, !alias.scope !381, !noundef !46
  %_10.i.i.i = trunc i8 %b.i.i to i1
  %shifted.i.i.i.i = lshr i32 %init.sroa.0.0.i, 1
  %_5.i.i.i.i = trunc i32 %init.sroa.0.0.i to i1
  %_4.i.i.i.i = xor i1 %_5.i.i.i.i, %_10.i.i.i
  %1 = xor i32 %shifted.i.i.i.i, -306674912
  %_0.sroa.0.0.i.i.i.i = select i1 %_4.i.i.i.i, i32 %1, i32 %shifted.i.i.i.i
  %2 = and i8 %b.i.i, 2
  %_10.1.i.i.i = icmp ne i8 %2, 0
  %shifted.i.1.i.i.i = lshr i32 %_0.sroa.0.0.i.i.i.i, 1
  %_5.i.1.i.i.i = trunc i32 %_0.sroa.0.0.i.i.i.i to i1
  %_4.i.1.i.i.i = xor i1 %_10.1.i.i.i, %_5.i.1.i.i.i
  %3 = xor i32 %shifted.i.1.i.i.i, -306674912
  %_0.sroa.0.0.i.1.i.i.i = select i1 %_4.i.1.i.i.i, i32 %3, i32 %shifted.i.1.i.i.i
  %4 = and i8 %b.i.i, 4
  %_10.2.i.i.i = icmp ne i8 %4, 0
  %shifted.i.2.i.i.i = lshr i32 %_0.sroa.0.0.i.1.i.i.i, 1
  %_5.i.2.i.i.i = trunc i32 %_0.sroa.0.0.i.1.i.i.i to i1
  %_4.i.2.i.i.i = xor i1 %_10.2.i.i.i, %_5.i.2.i.i.i
  %5 = xor i32 %shifted.i.2.i.i.i, -306674912
  %_0.sroa.0.0.i.2.i.i.i = select i1 %_4.i.2.i.i.i, i32 %5, i32 %shifted.i.2.i.i.i
  %6 = and i8 %b.i.i, 8
  %_10.3.i.i.i = icmp ne i8 %6, 0
  %shifted.i.3.i.i.i = lshr i32 %_0.sroa.0.0.i.2.i.i.i, 1
  %_5.i.3.i.i.i = trunc i32 %_0.sroa.0.0.i.2.i.i.i to i1
  %_4.i.3.i.i.i = xor i1 %_10.3.i.i.i, %_5.i.3.i.i.i
  %7 = xor i32 %shifted.i.3.i.i.i, -306674912
  %_0.sroa.0.0.i.3.i.i.i = select i1 %_4.i.3.i.i.i, i32 %7, i32 %shifted.i.3.i.i.i
  %8 = and i8 %b.i.i, 16
  %_10.4.i.i.i = icmp ne i8 %8, 0
  %shifted.i.4.i.i.i = lshr i32 %_0.sroa.0.0.i.3.i.i.i, 1
  %_5.i.4.i.i.i = trunc i32 %_0.sroa.0.0.i.3.i.i.i to i1
  %_4.i.4.i.i.i = xor i1 %_10.4.i.i.i, %_5.i.4.i.i.i
  %9 = xor i32 %shifted.i.4.i.i.i, -306674912
  %_0.sroa.0.0.i.4.i.i.i = select i1 %_4.i.4.i.i.i, i32 %9, i32 %shifted.i.4.i.i.i
  %10 = and i8 %b.i.i, 32
  %_10.5.i.i.i = icmp ne i8 %10, 0
  %shifted.i.5.i.i.i = lshr i32 %_0.sroa.0.0.i.4.i.i.i, 1
  %_5.i.5.i.i.i = trunc i32 %_0.sroa.0.0.i.4.i.i.i to i1
  %_4.i.5.i.i.i = xor i1 %_10.5.i.i.i, %_5.i.5.i.i.i
  %11 = xor i32 %shifted.i.5.i.i.i, -306674912
  %_0.sroa.0.0.i.5.i.i.i = select i1 %_4.i.5.i.i.i, i32 %11, i32 %shifted.i.5.i.i.i
  %12 = and i8 %b.i.i, 64
  %_10.6.i.i.i = icmp ne i8 %12, 0
  %shifted.i.6.i.i.i = lshr i32 %_0.sroa.0.0.i.5.i.i.i, 1
  %_5.i.6.i.i.i = trunc i32 %_0.sroa.0.0.i.5.i.i.i to i1
  %_4.i.6.i.i.i = xor i1 %_10.6.i.i.i, %_5.i.6.i.i.i
  %13 = xor i32 %shifted.i.6.i.i.i, -306674912
  %_0.sroa.0.0.i.6.i.i.i = select i1 %_4.i.6.i.i.i, i32 %13, i32 %shifted.i.6.i.i.i
  %_10.7.i.i.i = icmp slt i8 %b.i.i, 0
  %shifted.i.7.i.i.i = lshr i32 %_0.sroa.0.0.i.6.i.i.i, 1
  %_5.i.7.i.i.i = trunc i32 %_0.sroa.0.0.i.6.i.i.i to i1
  %_4.i.7.i.i.i = xor i1 %_10.7.i.i.i, %_5.i.7.i.i.i
  %14 = xor i32 %shifted.i.7.i.i.i, -306674912
  %_0.sroa.0.0.i.7.i.i.i = select i1 %_4.i.7.i.i.i, i32 %14, i32 %shifted.i.7.i.i.i
  %_24.i = add nuw nsw i32 %i.sroa.0.0.i, 1
  %_25.i = icmp eq i32 %_24.i, %data.1
  br i1 %_25.i, label %_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterhENtNtNtNtBb_4iter6traits8iterator8Iterator4foldmNCNvNtCs9CuNn8IFgV9_7kernels5crc328checksum0EB1J_.exit.loopexit, label %bb8.i

_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterhENtNtNtNtBb_4iter6traits8iterator8Iterator4foldmNCNvNtCs9CuNn8IFgV9_7kernels5crc328checksum0EB1J_.exit.loopexit: ; preds = %bb8.i
  %15 = xor i32 %_0.sroa.0.0.i.7.i.i.i, -1
  br label %_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterhENtNtNtNtBb_4iter6traits8iterator8Iterator4foldmNCNvNtCs9CuNn8IFgV9_7kernels5crc328checksum0EB1J_.exit

_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterhENtNtNtNtBb_4iter6traits8iterator8Iterator4foldmNCNvNtCs9CuNn8IFgV9_7kernels5crc328checksum0EB1J_.exit: ; preds = %_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterhENtNtNtNtBb_4iter6traits8iterator8Iterator4foldmNCNvNtCs9CuNn8IFgV9_7kernels5crc328checksum0EB1J_.exit.loopexit, %start
  %_0.sroa.0.0.i = phi i32 [ 0, %start ], [ %15, %_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterhENtNtNtNtBb_4iter6traits8iterator8Iterator4foldmNCNvNtCs9CuNn8IFgV9_7kernels5crc328checksum0EB1J_.exit.loopexit ]
  ret i32 %_0.sroa.0.0.i
}

; kernels::quant::requantize
; Function Attrs: nounwind
define dso_local noundef i8 @_RNvNtCs9CuNn8IFgV9_7kernels5quant10requantize(i32 noundef %acc, i32 noundef %rq.0, i32 noundef %rq.1, i8 noundef signext %output_zero_point, i8 noundef %act.0, i8 noundef %act.1) unnamed_addr #1 !guid !384 {
start:
  %args.i = alloca [16 x i8], align 4
  %max2.i = alloca [8 x i8], align 8
  %min1.i = alloca [8 x i8], align 8
; call kernels::quant::multiply_by_quantized_multiplier
  %v = tail call noundef i32 @_RNvNtCs9CuNn8IFgV9_7kernels5quant32multiply_by_quantized_multiplier(i32 noundef %acc, i32 noundef %rq.0, i32 noundef %rq.1) #30
  %_0.i.i = sext i8 %act.0 to i64
  %_0.i.i3 = sext i8 %act.1 to i64
  %_4.not.i = icmp sgt i8 %act.0, %act.1
  br i1 %_4.not.i, label %bb2.i, label %_RNvXs1f_NtNtCsfdHVUBLYipf_4core3cmp5implsxNtB8_3Ord5clamp.exit, !prof !51

bb2.i:                                            ; preds = %start
  call void @llvm.lifetime.start.p0(ptr nonnull %min1.i)
  store i64 %_0.i.i, ptr %min1.i, align 8
  call void @llvm.lifetime.start.p0(ptr nonnull %max2.i)
  store i64 %_0.i.i3, ptr %max2.i, align 8
  call void @llvm.lifetime.start.p0(ptr nonnull %args.i)
  store ptr %min1.i, ptr %args.i, align 4
  %_14.sroa.4.0..sroa_idx.i = getelementptr inbounds nuw i8, ptr %args.i, i32 4
  store ptr @_RNvXsR_NtNtCsfdHVUBLYipf_4core3fmt3numxNtB7_5Debug3fmt, ptr %_14.sroa.4.0..sroa_idx.i, align 4
  %0 = getelementptr inbounds nuw i8, ptr %args.i, i32 8
  store ptr %max2.i, ptr %0, align 4
  %_15.sroa.4.0..sroa_idx.i = getelementptr inbounds nuw i8, ptr %args.i, i32 12
  store ptr @_RNvXsR_NtNtCsfdHVUBLYipf_4core3fmt3numxNtB7_5Debug3fmt, ptr %_15.sroa.4.0..sroa_idx.i, align 4
; call core::panicking::panic_fmt
  call void @_RNvNtCsfdHVUBLYipf_4core9panicking9panic_fmt(ptr noundef nonnull @alloc_c04ec3b757b5ea96b9c02edd3d57a08e, ptr noundef nonnull %args.i, ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16) @alloc_253ee4b0fc43bfcab2c2fbcad91f75d9) #31
  unreachable

_RNvXs1f_NtNtCsfdHVUBLYipf_4core3cmp5implsxNtB8_3Ord5clamp.exit: ; preds = %start
  %_0.i2 = sext i32 %v to i64
  %_0.i = sext i8 %output_zero_point to i64
  %v1 = add nsw i64 %_0.i2, %_0.i
  %_7.i = icmp slt i64 %v1, %_0.i.i
  %max.self.i = tail call i64 @llvm.smin.i64(i64 range(i64 -2147483776, 2147483775) %v1, i64 range(i64 -128, 128) %_0.i.i3)
  %1 = trunc i64 %max.self.i to i8
  %_0 = select i1 %_7.i, i8 %act.0, i8 %1
  ret i8 %_0
}

; kernels::quant::quantize_multiplier
; Function Attrs: nounwind
define dso_local { i32, i32 } @_RNvNtCs9CuNn8IFgV9_7kernels5quant19quantize_multiplier(double noundef %real) unnamed_addr #1 !guid !385 {
start:
  %0 = alloca [16 x i8], align 8
  %_2.i = tail call double @llvm.fabs.f64(double %real)
  %_0.i = fcmp ueq double %_2.i, +inf
  br i1 %_0.i, label %bb3, label %bb2, !prof !51

bb3:                                              ; preds = %start
; call core::panicking::panic_fmt
  tail call void @_RNvNtCsfdHVUBLYipf_4core9panicking9panic_fmt(ptr noundef nonnull @alloc_cbe8703f6803762c8f49523cc49dff1a, ptr noundef nonnull inttoptr (i32 51 to ptr), ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16) @alloc_548b3e5cf678a5aec05cc383f3d991f7) #31
  unreachable

bb2:                                              ; preds = %start
  %_5 = fcmp oeq double %real, 0.000000e+00
  br i1 %_5, label %bb16, label %bb6

bb6:                                              ; preds = %bb2
  call void @llvm.lifetime.start.p0(ptr nonnull %0)
; call kernels::quant::frexp
  call fastcc void @_RNvNtCs9CuNn8IFgV9_7kernels5quant5frexp(ptr noalias nofree noundef sret([16 x i8]) align 8 captures(none) dereferenceable(16) %0, double noundef %real) #30
  %_8.0 = load double, ptr %0, align 8, !noundef !46
  %1 = getelementptr inbounds nuw i8, ptr %0, i32 8
  %_8.1 = load i32, ptr %1, align 8, !noundef !46
  call void @llvm.lifetime.end.p0(ptr nonnull %0)
  %x = fmul double %_8.0, f0x41E0000000000000
  %_0.i9 = tail call noundef double @llvm.copysign.f64(double 5.000000e-01, double %x)
  %_11 = fadd double %x, %_0.i9
  %2 = tail call i64 @llvm.fptosi.sat.i64.f64(double %_11)
  %_13 = icmp slt i64 %2, 2147483649
  br i1 %_13, label %bb9, label %bb10, !prof !169

bb10:                                             ; preds = %bb6
; call core::panicking::panic
  tail call void @_RNvNtCsfdHVUBLYipf_4core9panicking5panic(ptr noalias nofree noundef nonnull readonly captures(address, read_provenance) @alloc_218bec0d4e2643370fe42197f91a4995, i32 noundef 36, ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16) @alloc_4b7549e4804c30c6cb6cab23c27d22fd) #31
  unreachable

bb9:                                              ; preds = %bb6
  %3 = icmp eq i64 %2, 2147483648
  %extract.t = trunc i64 %2 to i32
  %spec.select = select i1 %3, i32 1073741824, i32 %extract.t
  %4 = zext i1 %3 to i32
  %spec.select6 = add i32 %_8.1, %4
  %_17 = icmp slt i32 %spec.select6, -31
  %spec.select7 = select i1 %_17, i32 0, i32 %spec.select6
  %spec.select8 = select i1 %_17, i32 0, i32 %spec.select
  br label %bb16

bb16:                                             ; preds = %bb9, %bb2
  %_0.sroa.4.0 = phi i32 [ 0, %bb2 ], [ %spec.select7, %bb9 ]
  %_0.sroa.0.0 = phi i32 [ 0, %bb2 ], [ %spec.select8, %bb9 ]
  %5 = insertvalue { i32, i32 } poison, i32 %_0.sroa.0.0, 0
  %6 = insertvalue { i32, i32 } %5, i32 %_0.sroa.4.0, 1
  ret { i32, i32 } %6
}

; kernels::quant::rounding_divide_by_pot
; Function Attrs: nounwind
define dso_local noundef i32 @_RNvNtCs9CuNn8IFgV9_7kernels5quant22rounding_divide_by_pot(i32 noundef %x, i32 noundef %0) unnamed_addr #1 !guid !386 {
start:
  %spec.select.i.i = icmp ult i32 %0, 32
  br i1 %spec.select.i.i, label %bb2, label %bb3, !prof !169

bb3:                                              ; preds = %start
; call core::panicking::panic_fmt
  tail call void @_RNvNtCsfdHVUBLYipf_4core9panicking9panic_fmt(ptr noundef nonnull @alloc_09fc19d018444de6144645b07a3ab017, ptr noundef nonnull inttoptr (i32 43 to ptr), ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16) @alloc_dd8780de05965533fd833b8104fd6cb4) #31
  unreachable

bb2:                                              ; preds = %start
  %1 = zext nneg i32 %0 to i64
  %notmask = shl nsw i64 -1, %1
  %2 = trunc nsw i64 %notmask to i32
  %mask = xor i32 %2, -1
  %remainder = and i32 %x, %mask
  %_12 = lshr i32 %mask, 1
  %x.lobit = lshr i32 %x, 31
  %threshold = add nuw nsw i32 %_12, %x.lobit
  %_15 = ashr i32 %x, %0
  %_17 = icmp sgt i32 %remainder, %threshold
  %_0.i = zext i1 %_17 to i32
  %_0 = add i32 %_15, %_0.i
  ret i32 %_0
}

; kernels::quant::multiply_by_quantized_multiplier
; Function Attrs: nounwind
define dso_local noundef i32 @_RNvNtCs9CuNn8IFgV9_7kernels5quant32multiply_by_quantized_multiplier(i32 noundef %x, i32 noundef %multiplier, i32 noundef %shift) unnamed_addr #1 !guid !387 {
start:
  %e.i = alloca [1 x i8], align 1
  %_6 = sub i32 0, %shift
  %_7 = icmp slt i32 %shift, 32
  br i1 %_7, label %bb3, label %bb4, !prof !169

bb4:                                              ; preds = %start
; call core::panicking::panic_fmt
  tail call void @_RNvNtCsfdHVUBLYipf_4core9panicking9panic_fmt(ptr noundef nonnull @alloc_2a715bf0e42d50a85bc979c67213a1a7, ptr noundef nonnull inttoptr (i32 47 to ptr), ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16) @alloc_952ed145626985c73854d103ef09695b) #31
  unreachable

bb3:                                              ; preds = %start
  %_0.i1 = tail call noundef i32 @llvm.smax.i32(i32 %shift, i32 0)
  %_0.i = sext i32 %x to i64
  %0 = zext nneg i32 %_0.i1 to i64
  %_12 = shl nsw i64 %_0.i, %0
  %_2.i = icmp slt i64 %_12, -2147483648
  br i1 %_2.i, label %_RNvXs2E_NtNtCsfdHVUBLYipf_4core7convert3numlINtB8_7TryFromxE8try_from.exit, label %bb2.i

bb2.i:                                            ; preds = %bb3
  %_3.i = icmp sgt i64 %_12, 2147483647
  br i1 %_3.i, label %_RNvXs2E_NtNtCsfdHVUBLYipf_4core7convert3numlINtB8_7TryFromxE8try_from.exit, label %bb4.i

bb4.i:                                            ; preds = %bb2.i
  %_4.i = trunc nsw i64 %_12 to i32
  br label %_RNvXs2E_NtNtCsfdHVUBLYipf_4core7convert3numlINtB8_7TryFromxE8try_from.exit

_RNvXs2E_NtNtCsfdHVUBLYipf_4core7convert3numlINtB8_7TryFromxE8try_from.exit: ; preds = %bb2.i, %bb3, %bb4.i
  %_11.sroa.910.0 = phi i32 [ %_4.i, %bb4.i ], [ undef, %bb3 ], [ undef, %bb2.i ]
  %_11.sroa.6.0 = phi i8 [ undef, %bb4.i ], [ 3, %bb3 ], [ 2, %bb2.i ]
  %_11.sroa.0.0.off0 = phi i1 [ false, %bb4.i ], [ true, %bb3 ], [ true, %bb2.i ]
  br i1 %_11.sroa.0.0.off0, label %bb2.i4, label %_RNvMNtCsfdHVUBLYipf_4core6resultINtB2_6ResultlNtNtNtB4_3num5error15TryFromIntErrorE6expectCs9CuNn8IFgV9_7kernels.exit, !prof !51

bb2.i4:                                           ; preds = %_RNvXs2E_NtNtCsfdHVUBLYipf_4core7convert3numlINtB8_7TryFromxE8try_from.exit
  call void @llvm.lifetime.start.p0(ptr nonnull %e.i), !noalias !388
  store i8 %_11.sroa.6.0, ptr %e.i, align 1, !noalias !388
; call core::result::unwrap_failed
  call void @_RNvNtCsfdHVUBLYipf_4core6result13unwrap_failed(ptr noalias nofree noundef nonnull readonly captures(address, read_provenance) @alloc_6529dfc6a1f7af4902b0cb8507245281, i32 noundef 24, ptr noundef nonnull %e.i, ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16) @vtable.1, ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16) @alloc_13bccecf5d45d27651038fa7ade70663) #31, !noalias !388
  unreachable

_RNvMNtCsfdHVUBLYipf_4core6resultINtB2_6ResultlNtNtNtB4_3num5error15TryFromIntErrorE6expectCs9CuNn8IFgV9_7kernels.exit: ; preds = %_RNvXs2E_NtNtCsfdHVUBLYipf_4core7convert3numlINtB8_7TryFromxE8try_from.exit
  %1 = icmp eq i32 %_11.sroa.910.0, -2147483648
  %2 = icmp eq i32 %multiplier, -2147483648
  %or.cond.i = and i1 %2, %1
  br i1 %or.cond.i, label %_RNvNtCs9CuNn8IFgV9_7kernels5quant37saturating_rounding_doubling_high_mul.exit, label %bb3.i5

bb3.i5:                                           ; preds = %_RNvMNtCsfdHVUBLYipf_4core6resultINtB2_6ResultlNtNtNtB4_3num5error15TryFromIntErrorE6expectCs9CuNn8IFgV9_7kernels.exit
  %_0.i1.i = sext i32 %_11.sroa.910.0 to i64
  %_0.i.i = sext i32 %multiplier to i64
  %ab.i = mul nsw i64 %_0.i1.i, %_0.i.i
  %_7.i = icmp sgt i64 %ab.i, -1
  %..i = select i1 %_7.i, i64 1073741824, i64 -1073741823
  %_9.i = add nsw i64 %..i, %ab.i
  %_8.i = sdiv i64 %_9.i, 2147483648
  %3 = trunc i64 %_8.i to i32
  br label %_RNvNtCs9CuNn8IFgV9_7kernels5quant37saturating_rounding_doubling_high_mul.exit

_RNvNtCs9CuNn8IFgV9_7kernels5quant37saturating_rounding_doubling_high_mul.exit: ; preds = %_RNvMNtCsfdHVUBLYipf_4core6resultINtB2_6ResultlNtNtNtB4_3num5error15TryFromIntErrorE6expectCs9CuNn8IFgV9_7kernels.exit, %bb3.i5
  %_0.sroa.0.0.i = phi i32 [ %3, %bb3.i5 ], [ 2147483647, %_RNvMNtCsfdHVUBLYipf_4core6resultINtB2_6ResultlNtNtNtB4_3num5error15TryFromIntErrorE6expectCs9CuNn8IFgV9_7kernels.exit ]
  %spec.select.i.i.i = icmp slt i32 %_6, 32
  br i1 %spec.select.i.i.i, label %_RNvNtCs9CuNn8IFgV9_7kernels5quant22rounding_divide_by_pot.exit, label %bb3.i6, !prof !169

bb3.i6:                                           ; preds = %_RNvNtCs9CuNn8IFgV9_7kernels5quant37saturating_rounding_doubling_high_mul.exit
; call core::panicking::panic_fmt
  tail call void @_RNvNtCsfdHVUBLYipf_4core9panicking9panic_fmt(ptr noundef nonnull @alloc_09fc19d018444de6144645b07a3ab017, ptr noundef nonnull inttoptr (i32 43 to ptr), ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16) @alloc_dd8780de05965533fd833b8104fd6cb4) #31
  unreachable

_RNvNtCs9CuNn8IFgV9_7kernels5quant22rounding_divide_by_pot.exit: ; preds = %_RNvNtCs9CuNn8IFgV9_7kernels5quant37saturating_rounding_doubling_high_mul.exit
  %_0.i2 = tail call noundef i32 @llvm.smax.i32(i32 %_6, i32 0)
  %4 = zext nneg i32 %_0.i2 to i64
  %notmask.i = shl nsw i64 -1, %4
  %5 = trunc nsw i64 %notmask.i to i32
  %mask.i = xor i32 %5, -1
  %remainder.i = and i32 %_0.sroa.0.0.i, %mask.i
  %_12.i = lshr i32 %mask.i, 1
  %x.lobit.i = lshr i32 %_0.sroa.0.0.i, 31
  %threshold.i = add nuw nsw i32 %x.lobit.i, %_12.i
  %_15.i = ashr i32 %_0.sroa.0.0.i, %_0.i2
  %_17.i = icmp sgt i32 %remainder.i, %threshold.i
  %_0.i.i8 = zext i1 %_17.i to i32
  %_0.i9 = add i32 %_15.i, %_0.i.i8
  ret i32 %_0.i9
}

; kernels::quant::saturating_rounding_doubling_high_mul
; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @_RNvNtCs9CuNn8IFgV9_7kernels5quant37saturating_rounding_doubling_high_mul(i32 noundef %a, i32 noundef %b) unnamed_addr #9 !guid !391 {
start:
  %0 = icmp eq i32 %a, -2147483648
  %1 = icmp eq i32 %b, -2147483648
  %or.cond = and i1 %0, %1
  br i1 %or.cond, label %bb9, label %bb3

bb3:                                              ; preds = %start
  %_0.i1 = sext i32 %a to i64
  %_0.i = sext i32 %b to i64
  %ab = mul nsw i64 %_0.i, %_0.i1
  %_7 = icmp sgt i64 %ab, -1
  %. = select i1 %_7, i64 1073741824, i64 -1073741823
  %_9 = add nsw i64 %., %ab
  %_8 = sdiv i64 %_9, 2147483648
  %2 = trunc i64 %_8 to i32
  br label %bb9

bb9:                                              ; preds = %start, %bb3
  %_0.sroa.0.0 = phi i32 [ %2, %bb3 ], [ 2147483647, %start ]
  ret i32 %_0.sroa.0.0
}

; kernels::quant::frexp
; Function Attrs: nofree nosync nounwind memory(argmem: write)
define internal fastcc void @_RNvNtCs9CuNn8IFgV9_7kernels5quant5frexp(ptr dead_on_unwind noalias nofree noundef nonnull writable writeonly sret([16 x i8]) align 8 captures(none) dereferenceable(16) initializes((0, 12)) %_0, double noundef %d) unnamed_addr #13 !guid !392 {
start:
  %0 = alloca [16 x i8], align 8
  %_0.i = bitcast double %d to i64
  %_5 = lshr i64 %_0.i, 52
  %1 = trunc nuw nsw i64 %_5 to i32
  %biased = and i32 %1, 2047
  %2 = icmp eq i32 %biased, 0
  br i1 %2, label %bb2, label %bb4

bb2:                                              ; preds = %start
  %_9 = fmul double %d, f0x43F0000000000000
  call void @llvm.lifetime.start.p0(ptr nonnull %0)
; call kernels::quant::frexp
  call fastcc void @_RNvNtCs9CuNn8IFgV9_7kernels5quant5frexp(ptr noalias nofree noundef sret([16 x i8]) align 8 captures(none) dereferenceable(16) %0, double noundef %_9) #30
  %_8.02 = load i64, ptr %0, align 8, !noundef !46
  %3 = getelementptr inbounds nuw i8, ptr %0, i32 8
  %_8.1 = load i32, ptr %3, align 8, !noundef !46
  call void @llvm.lifetime.end.p0(ptr nonnull %0)
  %_10 = add i32 %_8.1, -64
  br label %bb6

bb4:                                              ; preds = %start
  %_13 = and i64 %_0.i, -9218868437227405313
  %_12 = or disjoint i64 %_13, 4602678819172646912
  %_14 = add nsw i32 %biased, -1022
  br label %bb6

bb6:                                              ; preds = %bb4, %bb2
  %storemerge = phi i64 [ %_12, %bb4 ], [ %_8.02, %bb2 ]
  %_14.sink = phi i32 [ %_14, %bb4 ], [ %_10, %bb2 ]
  store i64 %storemerge, ptr %_0, align 8
  %4 = getelementptr inbounds nuw i8, ptr %_0, i32 8
  store i32 %_14.sink, ptr %4, align 8
  ret void
}

; kernels::chacha20::block_words
; Function Attrs: nofree norecurse nosync nounwind memory(argmem: readwrite, inaccessiblemem: readwrite)
define dso_local void @_RNvNtCs9CuNn8IFgV9_7kernels8chacha2011block_words(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([64 x i8]) align 4 captures(none) dereferenceable(64) initializes((0, 64)) %_0, ptr noalias nofree noundef readonly captures(none) dereferenceable(32) %key, i32 noundef %counter, ptr noalias nofree noundef readonly captures(none) dereferenceable(12) %nonce) unnamed_addr #14 !guid !393 {
start:
  %s = alloca [64 x i8], align 4
  tail call void @llvm.experimental.noalias.scope.decl(metadata !394)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !397)
  %s.sroa.0.i.sroa.7.16.copyload = load i32, ptr %key, align 1, !noalias !399
  %s.sroa.0.i.sroa.9.16.key.sroa_idx = getelementptr inbounds nuw i8, ptr %key, i32 4
  %s.sroa.0.i.sroa.9.16.copyload = load i32, ptr %s.sroa.0.i.sroa.9.16.key.sroa_idx, align 1, !noalias !399
  %s.sroa.0.i.sroa.10.16.key.sroa_idx = getelementptr inbounds nuw i8, ptr %key, i32 8
  %s.sroa.0.i.sroa.10.16.copyload = load i32, ptr %s.sroa.0.i.sroa.10.16.key.sroa_idx, align 1, !noalias !399
  %s.sroa.0.i.sroa.11.16.key.sroa_idx = getelementptr inbounds nuw i8, ptr %key, i32 12
  %s.sroa.0.i.sroa.11.16.copyload = load i32, ptr %s.sroa.0.i.sroa.11.16.key.sroa_idx, align 1, !noalias !399
  %s.sroa.0.i.sroa.12.16.key.sroa_idx = getelementptr inbounds nuw i8, ptr %key, i32 16
  %s.sroa.0.i.sroa.12.16.copyload = load i32, ptr %s.sroa.0.i.sroa.12.16.key.sroa_idx, align 1, !noalias !399
  %s.sroa.0.i.sroa.13.16.key.sroa_idx = getelementptr inbounds nuw i8, ptr %key, i32 20
  %s.sroa.0.i.sroa.13.16.copyload = load i32, ptr %s.sroa.0.i.sroa.13.16.key.sroa_idx, align 1, !noalias !399
  %s.sroa.0.i.sroa.14.16.key.sroa_idx = getelementptr inbounds nuw i8, ptr %key, i32 24
  %s.sroa.0.i.sroa.14.16.copyload = load i32, ptr %s.sroa.0.i.sroa.14.16.key.sroa_idx, align 1, !noalias !399
  %s.sroa.0.i.sroa.15.16.key.sroa_idx = getelementptr inbounds nuw i8, ptr %key, i32 28
  %s.sroa.0.i.sroa.15.16.copyload = load i32, ptr %s.sroa.0.i.sroa.15.16.key.sroa_idx, align 1, !noalias !399
  %init.sroa.18.52.copyload = load i32, ptr %nonce, align 1, !alias.scope !399, !noalias !400
  %init.sroa.20.52.nonce.sroa_idx = getelementptr inbounds nuw i8, ptr %nonce, i32 4
  %init.sroa.20.52.copyload = load i32, ptr %init.sroa.20.52.nonce.sroa_idx, align 1, !alias.scope !399, !noalias !400
  %init.sroa.21.52.nonce.sroa_idx = getelementptr inbounds nuw i8, ptr %nonce, i32 8
  %init.sroa.21.52.copyload = load i32, ptr %init.sroa.21.52.nonce.sroa_idx, align 1, !alias.scope !399, !noalias !400
  call void @llvm.lifetime.start.p0(ptr nonnull %s)
  store i32 1634760805, ptr %s, align 4
  %init.sroa.5.0.s.sroa_idx = getelementptr inbounds nuw i8, ptr %s, i32 4
  store i32 857760878, ptr %init.sroa.5.0.s.sroa_idx, align 4
  %init.sroa.6.0.s.sroa_idx = getelementptr inbounds nuw i8, ptr %s, i32 8
  store i32 2036477234, ptr %init.sroa.6.0.s.sroa_idx, align 4
  %init.sroa.7.0.s.sroa_idx = getelementptr inbounds nuw i8, ptr %s, i32 12
  store i32 1797285236, ptr %init.sroa.7.0.s.sroa_idx, align 4
  %init.sroa.8.0.s.sroa_idx = getelementptr inbounds nuw i8, ptr %s, i32 16
  store i32 %s.sroa.0.i.sroa.7.16.copyload, ptr %init.sroa.8.0.s.sroa_idx, align 4
  %init.sroa.9.0.s.sroa_idx = getelementptr inbounds nuw i8, ptr %s, i32 20
  store i32 %s.sroa.0.i.sroa.9.16.copyload, ptr %init.sroa.9.0.s.sroa_idx, align 4
  %init.sroa.10.0.s.sroa_idx = getelementptr inbounds nuw i8, ptr %s, i32 24
  store i32 %s.sroa.0.i.sroa.10.16.copyload, ptr %init.sroa.10.0.s.sroa_idx, align 4
  %init.sroa.11.0.s.sroa_idx = getelementptr inbounds nuw i8, ptr %s, i32 28
  store i32 %s.sroa.0.i.sroa.11.16.copyload, ptr %init.sroa.11.0.s.sroa_idx, align 4
  %init.sroa.12.0.s.sroa_idx = getelementptr inbounds nuw i8, ptr %s, i32 32
  store i32 %s.sroa.0.i.sroa.12.16.copyload, ptr %init.sroa.12.0.s.sroa_idx, align 4
  %init.sroa.13.0.s.sroa_idx = getelementptr inbounds nuw i8, ptr %s, i32 36
  store i32 %s.sroa.0.i.sroa.13.16.copyload, ptr %init.sroa.13.0.s.sroa_idx, align 4
  %init.sroa.14.0.s.sroa_idx = getelementptr inbounds nuw i8, ptr %s, i32 40
  store i32 %s.sroa.0.i.sroa.14.16.copyload, ptr %init.sroa.14.0.s.sroa_idx, align 4
  %init.sroa.15.0.s.sroa_idx = getelementptr inbounds nuw i8, ptr %s, i32 44
  store i32 %s.sroa.0.i.sroa.15.16.copyload, ptr %init.sroa.15.0.s.sroa_idx, align 4
  %init.sroa.16.0.s.sroa_idx = getelementptr inbounds nuw i8, ptr %s, i32 48
  store i32 %counter, ptr %init.sroa.16.0.s.sroa_idx, align 4
  %init.sroa.18.0.s.sroa_idx = getelementptr inbounds nuw i8, ptr %s, i32 52
  store i32 %init.sroa.18.52.copyload, ptr %init.sroa.18.0.s.sroa_idx, align 4
  %init.sroa.20.0.s.sroa_idx = getelementptr inbounds nuw i8, ptr %s, i32 56
  store i32 %init.sroa.20.52.copyload, ptr %init.sroa.20.0.s.sroa_idx, align 4
  %init.sroa.21.0.s.sroa_idx = getelementptr inbounds nuw i8, ptr %s, i32 60
  store i32 %init.sroa.21.52.copyload, ptr %init.sroa.21.0.s.sroa_idx, align 4
; call kernels::chacha20::rounds
  call void @_RNvNtCs9CuNn8IFgV9_7kernels8chacha206rounds(ptr noalias nofree noundef align 4 dereferenceable(64) %s) #30
  %_15 = load i32, ptr %s, align 4, !noundef !46
  %_0.i = add i32 %_15, 1634760805
  store i32 %_0.i, ptr %s, align 4
  %0 = getelementptr inbounds nuw i8, ptr %s, i32 4
  %_15.1 = load i32, ptr %0, align 4, !noundef !46
  %_0.i.1 = add i32 %_15.1, 857760878
  store i32 %_0.i.1, ptr %0, align 4
  %1 = getelementptr inbounds nuw i8, ptr %s, i32 8
  %_15.2 = load i32, ptr %1, align 4, !noundef !46
  %_0.i.2 = add i32 %_15.2, 2036477234
  store i32 %_0.i.2, ptr %1, align 4
  %2 = getelementptr inbounds nuw i8, ptr %s, i32 12
  %_15.3 = load i32, ptr %2, align 4, !noundef !46
  %_0.i.3 = add i32 %_15.3, 1797285236
  store i32 %_0.i.3, ptr %2, align 4
  %3 = getelementptr inbounds nuw i8, ptr %s, i32 16
  %_15.4 = load i32, ptr %3, align 4, !noundef !46
  %_0.i.4 = add i32 %s.sroa.0.i.sroa.7.16.copyload, %_15.4
  store i32 %_0.i.4, ptr %3, align 4
  %4 = getelementptr inbounds nuw i8, ptr %s, i32 20
  %_15.5 = load i32, ptr %4, align 4, !noundef !46
  %_0.i.5 = add i32 %s.sroa.0.i.sroa.9.16.copyload, %_15.5
  store i32 %_0.i.5, ptr %4, align 4
  %5 = getelementptr inbounds nuw i8, ptr %s, i32 24
  %_15.6 = load i32, ptr %5, align 4, !noundef !46
  %_0.i.6 = add i32 %s.sroa.0.i.sroa.10.16.copyload, %_15.6
  store i32 %_0.i.6, ptr %5, align 4
  %6 = getelementptr inbounds nuw i8, ptr %s, i32 28
  %_15.7 = load i32, ptr %6, align 4, !noundef !46
  %_0.i.7 = add i32 %s.sroa.0.i.sroa.11.16.copyload, %_15.7
  store i32 %_0.i.7, ptr %6, align 4
  %7 = getelementptr inbounds nuw i8, ptr %s, i32 32
  %_15.8 = load i32, ptr %7, align 4, !noundef !46
  %_0.i.8 = add i32 %s.sroa.0.i.sroa.12.16.copyload, %_15.8
  store i32 %_0.i.8, ptr %7, align 4
  %8 = getelementptr inbounds nuw i8, ptr %s, i32 36
  %_15.9 = load i32, ptr %8, align 4, !noundef !46
  %_0.i.9 = add i32 %s.sroa.0.i.sroa.13.16.copyload, %_15.9
  store i32 %_0.i.9, ptr %8, align 4
  %9 = getelementptr inbounds nuw i8, ptr %s, i32 40
  %_15.10 = load i32, ptr %9, align 4, !noundef !46
  %_0.i.10 = add i32 %s.sroa.0.i.sroa.14.16.copyload, %_15.10
  store i32 %_0.i.10, ptr %9, align 4
  %10 = getelementptr inbounds nuw i8, ptr %s, i32 44
  %_15.11 = load i32, ptr %10, align 4, !noundef !46
  %_0.i.11 = add i32 %s.sroa.0.i.sroa.15.16.copyload, %_15.11
  store i32 %_0.i.11, ptr %10, align 4
  %11 = getelementptr inbounds nuw i8, ptr %s, i32 48
  %_15.12 = load i32, ptr %11, align 4, !noundef !46
  %_0.i.12 = add i32 %counter, %_15.12
  store i32 %_0.i.12, ptr %11, align 4
  %12 = getelementptr inbounds nuw i8, ptr %s, i32 52
  %_15.13 = load i32, ptr %12, align 4, !noundef !46
  %_0.i.13 = add i32 %init.sroa.18.52.copyload, %_15.13
  store i32 %_0.i.13, ptr %12, align 4
  %13 = getelementptr inbounds nuw i8, ptr %s, i32 56
  %_15.14 = load i32, ptr %13, align 4, !noundef !46
  %_0.i.14 = add i32 %init.sroa.20.52.copyload, %_15.14
  store i32 %_0.i.14, ptr %13, align 4
  %14 = getelementptr inbounds nuw i8, ptr %s, i32 60
  %_15.15 = load i32, ptr %14, align 4, !noundef !46
  %_0.i.15 = add i32 %init.sroa.21.52.copyload, %_15.15
  store i32 %_0.i.15, ptr %14, align 4
  call void @llvm.memcpy.p0.p0.i32(ptr noundef nonnull align 4 dereferenceable(64) %_0, ptr noundef nonnull align 4 dereferenceable(64) %s, i32 64, i1 false)
  call void @llvm.lifetime.end.p0(ptr nonnull %s)
  ret void
}

; kernels::chacha20::initial_state
; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: readwrite)
define dso_local void @_RNvNtCs9CuNn8IFgV9_7kernels8chacha2013initial_state(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([64 x i8]) align 4 captures(none) dereferenceable(64) initializes((0, 64)) %_0, ptr noalias nofree noundef readonly captures(none) dereferenceable(32) %key, i32 noundef %counter, ptr noalias nofree noundef readonly captures(none) dereferenceable(12) %nonce) unnamed_addr #15 !guid !402 {
start:
  %s.sroa.0 = alloca [48 x i8], align 4
  call void @llvm.lifetime.start.p0(ptr nonnull %s.sroa.0)
  call void @llvm.memcpy.p0.p0.i32(ptr noundef nonnull align 4 dereferenceable(16) %s.sroa.0, ptr noundef nonnull align 4 dereferenceable(16) @alloc_a9d4c48c77227c2360691a0d9a1d7687, i32 16, i1 false), !alias.scope !403, !noalias !407
  %s.sroa.0.16.scevgep.sroa_idx = getelementptr inbounds nuw i8, ptr %s.sroa.0, i32 16
  call void @llvm.memcpy.p0.p0.i32(ptr noundef nonnull align 4 dereferenceable(32) %s.sroa.0.16.scevgep.sroa_idx, ptr noundef nonnull align 1 dereferenceable(32) %key, i32 32, i1 false)
  call void @llvm.memcpy.p0.p0.i32(ptr noundef nonnull align 4 dereferenceable(48) %_0, ptr noundef nonnull align 4 dereferenceable(48) %s.sroa.0, i32 48, i1 false)
  %s.sroa.6.0._0.sroa_idx = getelementptr inbounds nuw i8, ptr %_0, i32 48
  store i32 %counter, ptr %s.sroa.6.0._0.sroa_idx, align 4
  %s.sroa.7.0._0.sroa_idx = getelementptr inbounds nuw i8, ptr %_0, i32 52
  tail call void @llvm.memcpy.p0.p0.i32(ptr noundef nonnull align 4 dereferenceable(12) %s.sroa.7.0._0.sroa_idx, ptr noundef nonnull align 1 dereferenceable(12) %nonce, i32 12, i1 false)
  call void @llvm.lifetime.end.p0(ptr nonnull %s.sroa.0)
  ret void
}

; kernels::chacha20::quarter_round
; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: write)
define dso_local void @_RNvNtCs9CuNn8IFgV9_7kernels8chacha2013quarter_round(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([16 x i8]) align 4 captures(none) dereferenceable(16) initializes((0, 16)) %_0, i32 noundef %a, i32 noundef %b, i32 noundef %c, i32 noundef %d) unnamed_addr #0 !guid !409 {
start:
  %_0.i15 = add i32 %b, %a
  %_7 = xor i32 %d, %_0.i15
  %_0.i16 = tail call noundef i32 @llvm.fshl.i32(i32 %_7, i32 %_7, i32 16)
  %_0.i14 = add i32 %_0.i16, %c
  %_10 = xor i32 %_0.i14, %b
  %_0.i17 = tail call noundef i32 @llvm.fshl.i32(i32 %_10, i32 %_10, i32 12)
  %_0.i13 = add i32 %_0.i17, %_0.i15
  %_13 = xor i32 %_0.i13, %_0.i16
  %_0.i18 = tail call noundef i32 @llvm.fshl.i32(i32 %_13, i32 %_13, i32 8)
  %_0.i12 = add i32 %_0.i18, %_0.i14
  %_16 = xor i32 %_0.i12, %_0.i17
  %_0.i19 = tail call noundef i32 @llvm.fshl.i32(i32 %_16, i32 %_16, i32 7)
  store i32 %_0.i13, ptr %_0, align 4
  %0 = getelementptr inbounds nuw i8, ptr %_0, i32 4
  store i32 %_0.i19, ptr %0, align 4
  %1 = getelementptr inbounds nuw i8, ptr %_0, i32 8
  store i32 %_0.i12, ptr %1, align 4
  %2 = getelementptr inbounds nuw i8, ptr %_0, i32 12
  store i32 %_0.i18, ptr %2, align 4
  ret void
}

; kernels::chacha20::block
; Function Attrs: nofree norecurse nosync nounwind memory(argmem: readwrite, inaccessiblemem: readwrite)
define dso_local void @_RNvNtCs9CuNn8IFgV9_7kernels8chacha205block(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([64 x i8]) align 1 captures(none) dereferenceable(64) %_0, ptr noalias nofree noundef readonly captures(none) dereferenceable(32) %key, i32 noundef %counter, ptr noalias nofree noundef readonly captures(none) dereferenceable(12) %nonce) unnamed_addr #14 !guid !410 {
start:
  %_10 = alloca [64 x i8], align 4
  call void @llvm.lifetime.start.p0(ptr nonnull %_10)
; call kernels::chacha20::block_words
  call void @_RNvNtCs9CuNn8IFgV9_7kernels8chacha2011block_words(ptr noalias nofree noundef sret([64 x i8]) align 4 captures(none) dereferenceable(64) %_10, ptr noalias nofree noundef readonly captures(address, read_provenance) dereferenceable(32) %key, i32 noundef %counter, ptr noalias nofree noundef readonly captures(address, read_provenance) dereferenceable(12) %nonce) #30
  %_26 = load i32, ptr %_10, align 4, !noundef !46
  %iter.sroa.0.0.ptr = getelementptr inbounds nuw i8, ptr %_10, i32 4
  %_26.1 = load i32, ptr %iter.sroa.0.0.ptr, align 4, !noundef !46
  %iter.sroa.0.0.ptr.1 = getelementptr inbounds nuw i8, ptr %_10, i32 8
  %_26.2 = load i32, ptr %iter.sroa.0.0.ptr.1, align 4, !noundef !46
  %iter.sroa.0.0.ptr.2 = getelementptr inbounds nuw i8, ptr %_10, i32 12
  %_26.3 = load i32, ptr %iter.sroa.0.0.ptr.2, align 4, !noundef !46
  %iter.sroa.0.0.ptr.3 = getelementptr inbounds nuw i8, ptr %_10, i32 16
  %_26.4 = load i32, ptr %iter.sroa.0.0.ptr.3, align 4, !noundef !46
  %iter.sroa.0.0.ptr.4 = getelementptr inbounds nuw i8, ptr %_10, i32 20
  %_26.5 = load i32, ptr %iter.sroa.0.0.ptr.4, align 4, !noundef !46
  %iter.sroa.0.0.ptr.5 = getelementptr inbounds nuw i8, ptr %_10, i32 24
  %_26.6 = load i32, ptr %iter.sroa.0.0.ptr.5, align 4, !noundef !46
  %iter.sroa.0.0.ptr.6 = getelementptr inbounds nuw i8, ptr %_10, i32 28
  %_26.7 = load i32, ptr %iter.sroa.0.0.ptr.6, align 4, !noundef !46
  %iter.sroa.0.0.ptr.7 = getelementptr inbounds nuw i8, ptr %_10, i32 32
  %_26.8 = load i32, ptr %iter.sroa.0.0.ptr.7, align 4, !noundef !46
  %iter.sroa.0.0.ptr.8 = getelementptr inbounds nuw i8, ptr %_10, i32 36
  %_26.9 = load i32, ptr %iter.sroa.0.0.ptr.8, align 4, !noundef !46
  %iter.sroa.0.0.ptr.9 = getelementptr inbounds nuw i8, ptr %_10, i32 40
  %_26.10 = load i32, ptr %iter.sroa.0.0.ptr.9, align 4, !noundef !46
  %iter.sroa.0.0.ptr.10 = getelementptr inbounds nuw i8, ptr %_10, i32 44
  %_26.11 = load i32, ptr %iter.sroa.0.0.ptr.10, align 4, !noundef !46
  %iter.sroa.0.0.ptr.11 = getelementptr inbounds nuw i8, ptr %_10, i32 48
  %_26.12 = load i32, ptr %iter.sroa.0.0.ptr.11, align 4, !noundef !46
  %iter.sroa.0.0.ptr.12 = getelementptr inbounds nuw i8, ptr %_10, i32 52
  %_26.13 = load i32, ptr %iter.sroa.0.0.ptr.12, align 4, !noundef !46
  %iter.sroa.0.0.ptr.13 = getelementptr inbounds nuw i8, ptr %_10, i32 56
  %_26.14 = load i32, ptr %iter.sroa.0.0.ptr.13, align 4, !noundef !46
  %iter.sroa.0.0.ptr.14 = getelementptr inbounds nuw i8, ptr %_10, i32 60
  %_26.15 = load i32, ptr %iter.sroa.0.0.ptr.14, align 4, !noundef !46
  call void @llvm.lifetime.end.p0(ptr nonnull %_10)
  store i32 %_26, ptr %_0, align 1
  %out.sroa.5.0._0.sroa_idx = getelementptr inbounds nuw i8, ptr %_0, i32 4
  store i32 %_26.1, ptr %out.sroa.5.0._0.sroa_idx, align 1
  %out.sroa.6.0._0.sroa_idx = getelementptr inbounds nuw i8, ptr %_0, i32 8
  store i32 %_26.2, ptr %out.sroa.6.0._0.sroa_idx, align 1
  %out.sroa.7.0._0.sroa_idx = getelementptr inbounds nuw i8, ptr %_0, i32 12
  store i32 %_26.3, ptr %out.sroa.7.0._0.sroa_idx, align 1
  %out.sroa.8.0._0.sroa_idx = getelementptr inbounds nuw i8, ptr %_0, i32 16
  store i32 %_26.4, ptr %out.sroa.8.0._0.sroa_idx, align 1
  %out.sroa.9.0._0.sroa_idx = getelementptr inbounds nuw i8, ptr %_0, i32 20
  store i32 %_26.5, ptr %out.sroa.9.0._0.sroa_idx, align 1
  %out.sroa.10.0._0.sroa_idx = getelementptr inbounds nuw i8, ptr %_0, i32 24
  store i32 %_26.6, ptr %out.sroa.10.0._0.sroa_idx, align 1
  %out.sroa.11.0._0.sroa_idx = getelementptr inbounds nuw i8, ptr %_0, i32 28
  store i32 %_26.7, ptr %out.sroa.11.0._0.sroa_idx, align 1
  %out.sroa.12.0._0.sroa_idx = getelementptr inbounds nuw i8, ptr %_0, i32 32
  store i32 %_26.8, ptr %out.sroa.12.0._0.sroa_idx, align 1
  %out.sroa.13.0._0.sroa_idx = getelementptr inbounds nuw i8, ptr %_0, i32 36
  store i32 %_26.9, ptr %out.sroa.13.0._0.sroa_idx, align 1
  %out.sroa.14.0._0.sroa_idx = getelementptr inbounds nuw i8, ptr %_0, i32 40
  store i32 %_26.10, ptr %out.sroa.14.0._0.sroa_idx, align 1
  %out.sroa.15.0._0.sroa_idx = getelementptr inbounds nuw i8, ptr %_0, i32 44
  store i32 %_26.11, ptr %out.sroa.15.0._0.sroa_idx, align 1
  %out.sroa.16.0._0.sroa_idx = getelementptr inbounds nuw i8, ptr %_0, i32 48
  store i32 %_26.12, ptr %out.sroa.16.0._0.sroa_idx, align 1
  %out.sroa.17.0._0.sroa_idx = getelementptr inbounds nuw i8, ptr %_0, i32 52
  store i32 %_26.13, ptr %out.sroa.17.0._0.sroa_idx, align 1
  %out.sroa.18.0._0.sroa_idx = getelementptr inbounds nuw i8, ptr %_0, i32 56
  store i32 %_26.14, ptr %out.sroa.18.0._0.sroa_idx, align 1
  %out.sroa.19.0._0.sroa_idx = getelementptr inbounds nuw i8, ptr %_0, i32 60
  store i32 %_26.15, ptr %out.sroa.19.0._0.sroa_idx, align 1
  ret void
}

; kernels::chacha20::rounds
; Function Attrs: nofree norecurse nosync nounwind memory(argmem: readwrite)
define dso_local void @_RNvNtCs9CuNn8IFgV9_7kernels8chacha206rounds(ptr noalias nofree noundef align 4 captures(none) dereferenceable(64) %s) unnamed_addr #16 !guid !411 {
start:
  %0 = getelementptr inbounds nuw i8, ptr %s, i32 16
  %1 = getelementptr inbounds nuw i8, ptr %s, i32 32
  %2 = getelementptr inbounds nuw i8, ptr %s, i32 48
  %3 = getelementptr inbounds nuw i8, ptr %s, i32 4
  %4 = getelementptr inbounds nuw i8, ptr %s, i32 20
  %5 = getelementptr inbounds nuw i8, ptr %s, i32 36
  %6 = getelementptr inbounds nuw i8, ptr %s, i32 52
  %7 = getelementptr inbounds nuw i8, ptr %s, i32 8
  %8 = getelementptr inbounds nuw i8, ptr %s, i32 24
  %9 = getelementptr inbounds nuw i8, ptr %s, i32 40
  %10 = getelementptr inbounds nuw i8, ptr %s, i32 56
  %11 = getelementptr inbounds nuw i8, ptr %s, i32 12
  %12 = getelementptr inbounds nuw i8, ptr %s, i32 28
  %13 = getelementptr inbounds nuw i8, ptr %s, i32 44
  %14 = getelementptr inbounds nuw i8, ptr %s, i32 60
  %s.promoted = load i32, ptr %s, align 4
  %.promoted = load i32, ptr %0, align 4
  %.promoted116 = load i32, ptr %1, align 4
  %.promoted118 = load i32, ptr %2, align 4
  %.promoted120 = load i32, ptr %3, align 4
  %.promoted122 = load i32, ptr %4, align 4
  %.promoted124 = load i32, ptr %5, align 4
  %.promoted126 = load i32, ptr %6, align 4
  %.promoted128 = load i32, ptr %7, align 4
  %.promoted130 = load i32, ptr %8, align 4
  %.promoted132 = load i32, ptr %9, align 4
  %.promoted134 = load i32, ptr %10, align 4
  %.promoted136 = load i32, ptr %11, align 4
  %.promoted138 = load i32, ptr %12, align 4
  %.promoted140 = load i32, ptr %13, align 4
  %.promoted142 = load i32, ptr %14, align 4
  br label %bb5

bb5:                                              ; preds = %start, %bb5
  %iter.sroa.0.0160 = phi i32 [ 0, %start ], [ %spec.select, %bb5 ]
  %_0.i13.i.i59114159 = phi i32 [ %s.promoted, %start ], [ %_0.i13.i.i59, %bb5 ]
  %_13.i115158 = phi i32 [ %.promoted, %start ], [ %_0.i19.i.i112, %bb5 ]
  %_15.i117157 = phi i32 [ %.promoted116, %start ], [ %_0.i12.i.i94, %bb5 ]
  %_17.i119156 = phi i32 [ %.promoted118, %start ], [ %_0.i18.i.i77, %bb5 ]
  %_11.i1121155 = phi i32 [ %.promoted120, %start ], [ %_0.i13.i.i75, %bb5 ]
  %_13.i2123154 = phi i32 [ %.promoted122, %start ], [ %_0.i19.i.i64, %bb5 ]
  %_15.i3125153 = phi i32 [ %.promoted124, %start ], [ %_0.i12.i.i110, %bb5 ]
  %_17.i4127152 = phi i32 [ %.promoted126, %start ], [ %_0.i18.i.i93, %bb5 ]
  %_11.i17129151 = phi i32 [ %.promoted128, %start ], [ %_0.i13.i.i91, %bb5 ]
  %_13.i18131150 = phi i32 [ %.promoted130, %start ], [ %_0.i19.i.i80, %bb5 ]
  %_15.i19133149 = phi i32 [ %.promoted132, %start ], [ %_0.i12.i.i62, %bb5 ]
  %_17.i20135148 = phi i32 [ %.promoted134, %start ], [ %_0.i18.i.i109, %bb5 ]
  %_11.i33137147 = phi i32 [ %.promoted136, %start ], [ %_0.i13.i.i107, %bb5 ]
  %_13.i34139146 = phi i32 [ %.promoted138, %start ], [ %_0.i19.i.i96, %bb5 ]
  %_15.i35141145 = phi i32 [ %.promoted140, %start ], [ %_0.i12.i.i78, %bb5 ]
  %_17.i36143144 = phi i32 [ %.promoted142, %start ], [ %_0.i18.i.i61, %bb5 ]
  %spec.select = add nuw nsw i32 %iter.sroa.0.0160, 1
  %_0.i15.i.i = add i32 %_13.i115158, %_0.i13.i.i59114159
  %_7.i.i = xor i32 %_17.i119156, %_0.i15.i.i
  %_0.i16.i.i = tail call noundef i32 @llvm.fshl.i32(i32 %_7.i.i, i32 %_7.i.i, i32 16)
  %_0.i14.i.i = add i32 %_0.i16.i.i, %_15.i117157
  %_10.i.i = xor i32 %_0.i14.i.i, %_13.i115158
  %_0.i17.i.i = tail call noundef i32 @llvm.fshl.i32(i32 %_10.i.i, i32 %_10.i.i, i32 12)
  %_0.i13.i.i = add i32 %_0.i17.i.i, %_0.i15.i.i
  %_13.i.i = xor i32 %_0.i13.i.i, %_0.i16.i.i
  %_0.i18.i.i = tail call noundef i32 @llvm.fshl.i32(i32 %_13.i.i, i32 %_13.i.i, i32 8)
  %_0.i12.i.i = add i32 %_0.i18.i.i, %_0.i14.i.i
  %_16.i.i = xor i32 %_0.i12.i.i, %_0.i17.i.i
  %_0.i19.i.i = tail call noundef i32 @llvm.fshl.i32(i32 %_16.i.i, i32 %_16.i.i, i32 7)
  %_0.i15.i.i5 = add i32 %_13.i2123154, %_11.i1121155
  %_7.i.i6 = xor i32 %_17.i4127152, %_0.i15.i.i5
  %_0.i16.i.i7 = tail call noundef i32 @llvm.fshl.i32(i32 %_7.i.i6, i32 %_7.i.i6, i32 16)
  %_0.i14.i.i8 = add i32 %_0.i16.i.i7, %_15.i3125153
  %_10.i.i9 = xor i32 %_0.i14.i.i8, %_13.i2123154
  %_0.i17.i.i10 = tail call noundef i32 @llvm.fshl.i32(i32 %_10.i.i9, i32 %_10.i.i9, i32 12)
  %_0.i13.i.i11 = add i32 %_0.i17.i.i10, %_0.i15.i.i5
  %_13.i.i12 = xor i32 %_0.i13.i.i11, %_0.i16.i.i7
  %_0.i18.i.i13 = tail call noundef i32 @llvm.fshl.i32(i32 %_13.i.i12, i32 %_13.i.i12, i32 8)
  %_0.i12.i.i14 = add i32 %_0.i18.i.i13, %_0.i14.i.i8
  %_16.i.i15 = xor i32 %_0.i12.i.i14, %_0.i17.i.i10
  %_0.i19.i.i16 = tail call noundef i32 @llvm.fshl.i32(i32 %_16.i.i15, i32 %_16.i.i15, i32 7)
  %_0.i15.i.i21 = add i32 %_13.i18131150, %_11.i17129151
  %_7.i.i22 = xor i32 %_17.i20135148, %_0.i15.i.i21
  %_0.i16.i.i23 = tail call noundef i32 @llvm.fshl.i32(i32 %_7.i.i22, i32 %_7.i.i22, i32 16)
  %_0.i14.i.i24 = add i32 %_0.i16.i.i23, %_15.i19133149
  %_10.i.i25 = xor i32 %_0.i14.i.i24, %_13.i18131150
  %_0.i17.i.i26 = tail call noundef i32 @llvm.fshl.i32(i32 %_10.i.i25, i32 %_10.i.i25, i32 12)
  %_0.i13.i.i27 = add i32 %_0.i17.i.i26, %_0.i15.i.i21
  %_13.i.i28 = xor i32 %_0.i13.i.i27, %_0.i16.i.i23
  %_0.i18.i.i29 = tail call noundef i32 @llvm.fshl.i32(i32 %_13.i.i28, i32 %_13.i.i28, i32 8)
  %_0.i12.i.i30 = add i32 %_0.i18.i.i29, %_0.i14.i.i24
  %_16.i.i31 = xor i32 %_0.i12.i.i30, %_0.i17.i.i26
  %_0.i19.i.i32 = tail call noundef i32 @llvm.fshl.i32(i32 %_16.i.i31, i32 %_16.i.i31, i32 7)
  %_0.i15.i.i37 = add i32 %_13.i34139146, %_11.i33137147
  %_7.i.i38 = xor i32 %_17.i36143144, %_0.i15.i.i37
  %_0.i16.i.i39 = tail call noundef i32 @llvm.fshl.i32(i32 %_7.i.i38, i32 %_7.i.i38, i32 16)
  %_0.i14.i.i40 = add i32 %_0.i16.i.i39, %_15.i35141145
  %_10.i.i41 = xor i32 %_0.i14.i.i40, %_13.i34139146
  %_0.i17.i.i42 = tail call noundef i32 @llvm.fshl.i32(i32 %_10.i.i41, i32 %_10.i.i41, i32 12)
  %_0.i13.i.i43 = add i32 %_0.i17.i.i42, %_0.i15.i.i37
  %_13.i.i44 = xor i32 %_0.i13.i.i43, %_0.i16.i.i39
  %_0.i18.i.i45 = tail call noundef i32 @llvm.fshl.i32(i32 %_13.i.i44, i32 %_13.i.i44, i32 8)
  %_0.i12.i.i46 = add i32 %_0.i18.i.i45, %_0.i14.i.i40
  %_16.i.i47 = xor i32 %_0.i12.i.i46, %_0.i17.i.i42
  %_0.i19.i.i48 = tail call noundef i32 @llvm.fshl.i32(i32 %_16.i.i47, i32 %_16.i.i47, i32 7)
  %_0.i15.i.i53 = add i32 %_0.i19.i.i16, %_0.i13.i.i
  %_7.i.i54 = xor i32 %_0.i18.i.i45, %_0.i15.i.i53
  %_0.i16.i.i55 = tail call noundef i32 @llvm.fshl.i32(i32 %_7.i.i54, i32 %_7.i.i54, i32 16)
  %_0.i14.i.i56 = add i32 %_0.i16.i.i55, %_0.i12.i.i30
  %_10.i.i57 = xor i32 %_0.i14.i.i56, %_0.i19.i.i16
  %_0.i17.i.i58 = tail call noundef i32 @llvm.fshl.i32(i32 %_10.i.i57, i32 %_10.i.i57, i32 12)
  %_0.i13.i.i59 = add i32 %_0.i17.i.i58, %_0.i15.i.i53
  %_13.i.i60 = xor i32 %_0.i13.i.i59, %_0.i16.i.i55
  %_0.i18.i.i61 = tail call noundef i32 @llvm.fshl.i32(i32 %_13.i.i60, i32 %_13.i.i60, i32 8)
  %_0.i12.i.i62 = add i32 %_0.i18.i.i61, %_0.i14.i.i56
  %_16.i.i63 = xor i32 %_0.i12.i.i62, %_0.i17.i.i58
  %_0.i19.i.i64 = tail call noundef i32 @llvm.fshl.i32(i32 %_16.i.i63, i32 %_16.i.i63, i32 7)
  %_0.i15.i.i69 = add i32 %_0.i19.i.i32, %_0.i13.i.i11
  %_7.i.i70 = xor i32 %_0.i15.i.i69, %_0.i18.i.i
  %_0.i16.i.i71 = tail call noundef i32 @llvm.fshl.i32(i32 %_7.i.i70, i32 %_7.i.i70, i32 16)
  %_0.i14.i.i72 = add i32 %_0.i12.i.i46, %_0.i16.i.i71
  %_10.i.i73 = xor i32 %_0.i14.i.i72, %_0.i19.i.i32
  %_0.i17.i.i74 = tail call noundef i32 @llvm.fshl.i32(i32 %_10.i.i73, i32 %_10.i.i73, i32 12)
  %_0.i13.i.i75 = add i32 %_0.i17.i.i74, %_0.i15.i.i69
  %_13.i.i76 = xor i32 %_0.i13.i.i75, %_0.i16.i.i71
  %_0.i18.i.i77 = tail call noundef i32 @llvm.fshl.i32(i32 %_13.i.i76, i32 %_13.i.i76, i32 8)
  %_0.i12.i.i78 = add i32 %_0.i18.i.i77, %_0.i14.i.i72
  %_16.i.i79 = xor i32 %_0.i12.i.i78, %_0.i17.i.i74
  %_0.i19.i.i80 = tail call noundef i32 @llvm.fshl.i32(i32 %_16.i.i79, i32 %_16.i.i79, i32 7)
  %_0.i15.i.i85 = add i32 %_0.i19.i.i48, %_0.i13.i.i27
  %_7.i.i86 = xor i32 %_0.i15.i.i85, %_0.i18.i.i13
  %_0.i16.i.i87 = tail call noundef i32 @llvm.fshl.i32(i32 %_7.i.i86, i32 %_7.i.i86, i32 16)
  %_0.i14.i.i88 = add i32 %_0.i16.i.i87, %_0.i12.i.i
  %_10.i.i89 = xor i32 %_0.i14.i.i88, %_0.i19.i.i48
  %_0.i17.i.i90 = tail call noundef i32 @llvm.fshl.i32(i32 %_10.i.i89, i32 %_10.i.i89, i32 12)
  %_0.i13.i.i91 = add i32 %_0.i17.i.i90, %_0.i15.i.i85
  %_13.i.i92 = xor i32 %_0.i13.i.i91, %_0.i16.i.i87
  %_0.i18.i.i93 = tail call noundef i32 @llvm.fshl.i32(i32 %_13.i.i92, i32 %_13.i.i92, i32 8)
  %_0.i12.i.i94 = add i32 %_0.i18.i.i93, %_0.i14.i.i88
  %_16.i.i95 = xor i32 %_0.i12.i.i94, %_0.i17.i.i90
  %_0.i19.i.i96 = tail call noundef i32 @llvm.fshl.i32(i32 %_16.i.i95, i32 %_16.i.i95, i32 7)
  %_0.i15.i.i101 = add i32 %_0.i13.i.i43, %_0.i19.i.i
  %_7.i.i102 = xor i32 %_0.i15.i.i101, %_0.i18.i.i29
  %_0.i16.i.i103 = tail call noundef i32 @llvm.fshl.i32(i32 %_7.i.i102, i32 %_7.i.i102, i32 16)
  %_0.i14.i.i104 = add i32 %_0.i16.i.i103, %_0.i12.i.i14
  %_10.i.i105 = xor i32 %_0.i14.i.i104, %_0.i19.i.i
  %_0.i17.i.i106 = tail call noundef i32 @llvm.fshl.i32(i32 %_10.i.i105, i32 %_10.i.i105, i32 12)
  %_0.i13.i.i107 = add i32 %_0.i17.i.i106, %_0.i15.i.i101
  %_13.i.i108 = xor i32 %_0.i13.i.i107, %_0.i16.i.i103
  %_0.i18.i.i109 = tail call noundef i32 @llvm.fshl.i32(i32 %_13.i.i108, i32 %_13.i.i108, i32 8)
  %_0.i12.i.i110 = add i32 %_0.i18.i.i109, %_0.i14.i.i104
  %_16.i.i111 = xor i32 %_0.i12.i.i110, %_0.i17.i.i106
  %_0.i19.i.i112 = tail call noundef i32 @llvm.fshl.i32(i32 %_16.i.i111, i32 %_16.i.i111, i32 7)
  %exitcond.not = icmp eq i32 %spec.select, 10
  br i1 %exitcond.not, label %bb6, label %bb5

bb6:                                              ; preds = %bb5
  store i32 %_0.i13.i.i59, ptr %s, align 4
  store i32 %_0.i19.i.i112, ptr %0, align 4
  store i32 %_0.i12.i.i94, ptr %1, align 4
  store i32 %_0.i18.i.i77, ptr %2, align 4
  store i32 %_0.i13.i.i75, ptr %3, align 4
  store i32 %_0.i19.i.i64, ptr %4, align 4
  store i32 %_0.i12.i.i110, ptr %5, align 4
  store i32 %_0.i18.i.i93, ptr %6, align 4
  store i32 %_0.i13.i.i91, ptr %7, align 4
  store i32 %_0.i19.i.i80, ptr %8, align 4
  store i32 %_0.i12.i.i62, ptr %9, align 4
  store i32 %_0.i18.i.i109, ptr %10, align 4
  store i32 %_0.i13.i.i107, ptr %11, align 4
  store i32 %_0.i19.i.i96, ptr %12, align 4
  store i32 %_0.i12.i.i78, ptr %13, align 4
  store i32 %_0.i18.i.i61, ptr %14, align 4
  ret void
}

; kernels::chacha20::encrypt
; Function Attrs: nounwind
define dso_local void @_RNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([12 x i8]) align 4 captures(none) dereferenceable(12) %_0, ptr noalias nofree noundef readonly captures(none) dereferenceable(32) %key, i32 noundef %counter, ptr noalias nofree noundef readonly captures(none) dereferenceable(12) %nonce, ptr noalias nofree noundef nonnull readonly captures(address, read_provenance) %data.0, i32 noundef range(i32 0, -2147483648) %data.1) unnamed_addr #1 !guid !412 {
start:
  %out.i = alloca [64 x i8], align 4
  %_21 = alloca [88 x i8], align 4
  %out = alloca [12 x i8], align 4
  call void @llvm.lifetime.start.p0(ptr nonnull %out)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !413)
  %0 = icmp eq i32 %data.1, 0
  br i1 %0, label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i, label %bb3.i.i.i

bb3.i.i.i:                                        ; preds = %start
; call __rustc::__rust_no_alloc_shim_is_unstable_v2
  tail call void @_RNvCs5WqGp7zLRnA_7___rustc35___rust_no_alloc_shim_is_unstable_v2() #30, !noalias !416
; call __rustc::__rust_alloc
  %1 = tail call noundef ptr @_RNvCs5WqGp7zLRnA_7___rustc12___rust_alloc(i32 noundef range(i32 0, -2147483648) %data.1, i32 noundef range(i32 1, -2147483647) 1) #30, !noalias !416
  %2 = icmp eq ptr %1, null
  br i1 %2, label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i, label %bb10.i.i.i

bb10.i.i.i:                                       ; preds = %bb3.i.i.i
  %3 = ptrtoint ptr %1 to i32
  br label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i

_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i: ; preds = %bb10.i.i.i, %bb3.i.i.i, %start
  %_4.sroa.13.0.i.i = phi i32 [ %3, %bb10.i.i.i ], [ %data.1, %bb3.i.i.i ], [ 1, %start ]
  %_4.sroa.7.0.i.i = phi i32 [ %data.1, %bb10.i.i.i ], [ 1, %bb3.i.i.i ], [ 0, %start ]
  %_4.sroa.0.0.i.i = phi i1 [ false, %bb10.i.i.i ], [ true, %bb3.i.i.i ], [ false, %start ]
  br i1 %_4.sroa.0.0.i.i, label %bb3.i.i, label %_RNvMNtCs2EW9f0pCjTn_5alloc3vecINtB2_3VechE13with_capacityCs9CuNn8IFgV9_7kernels.exit, !prof !51

bb3.i.i:                                          ; preds = %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i
; call alloc::raw_vec::handle_error
  tail call void @_RNvNtCs2EW9f0pCjTn_5alloc7raw_vec12handle_error(i32 noundef %_4.sroa.7.0.i.i, i32 %_4.sroa.13.0.i.i) #31, !noalias !413
  unreachable

_RNvMNtCs2EW9f0pCjTn_5alloc3vecINtB2_3VechE13with_capacityCs9CuNn8IFgV9_7kernels.exit: ; preds = %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i
  %4 = inttoptr i32 %_4.sroa.13.0.i.i to ptr
  %_7.i.i = icmp samesign ule i32 %data.1, %_4.sroa.7.0.i.i
  tail call void @llvm.assume(i1 %_7.i.i)
  store i32 %_4.sroa.7.0.i.i, ptr %out, align 4, !alias.scope !413
  %5 = getelementptr inbounds nuw i8, ptr %out, i32 4
  store ptr %4, ptr %5, align 4, !alias.scope !413
  %6 = getelementptr inbounds nuw i8, ptr %out, i32 8
  store i32 0, ptr %6, align 4, !alias.scope !413
  %_22.sroa.4.0._21.sroa_idx = getelementptr inbounds nuw i8, ptr %_21, i32 4
  %_22.sroa.5.0._21.sroa_idx = getelementptr inbounds nuw i8, ptr %_21, i32 8
  %_22.sroa.6.0._21.sroa_idx = getelementptr inbounds nuw i8, ptr %_21, i32 12
  %_22.sroa.7.0._21.sroa_idx = getelementptr inbounds nuw i8, ptr %_21, i32 16
  %_22.sroa.8.0._21.sroa_idx = getelementptr inbounds nuw i8, ptr %_21, i32 80
  %_22.sroa.9.0._21.sroa_idx = getelementptr inbounds nuw i8, ptr %_21, i32 84
  br label %bb5

bb5:                                              ; preds = %_RINvXsj_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechEINtNtNtNtCsfdHVUBLYipf_4core4iter6traits7collect6ExtendhE6extendINtNtNtBP_8adapters3map3MapINtNtB1P_3zip3ZipINtNtNtBR_5slice4iter4IterhEINtNtNtBR_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3C_.exit, %_RNvMNtCs2EW9f0pCjTn_5alloc3vecINtB2_3VechE13with_capacityCs9CuNn8IFgV9_7kernels.exit
  %iter.sroa.0.0 = phi ptr [ %data.0, %_RNvMNtCs2EW9f0pCjTn_5alloc3vecINtB2_3VechE13with_capacityCs9CuNn8IFgV9_7kernels.exit ], [ %iter.sroa.0.1, %_RINvXsj_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechEINtNtNtNtCsfdHVUBLYipf_4core4iter6traits7collect6ExtendhE6extendINtNtNtBP_8adapters3map3MapINtNtB1P_3zip3ZipINtNtNtBR_5slice4iter4IterhEINtNtNtBR_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3C_.exit ]
  %iter.sroa.5.0 = phi i32 [ %data.1, %_RNvMNtCs2EW9f0pCjTn_5alloc3vecINtB2_3VechE13with_capacityCs9CuNn8IFgV9_7kernels.exit ], [ %iter.sroa.5.1, %_RINvXsj_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechEINtNtNtNtCsfdHVUBLYipf_4core4iter6traits7collect6ExtendhE6extendINtNtNtBP_8adapters3map3MapINtNtB1P_3zip3ZipINtNtNtBR_5slice4iter4IterhEINtNtNtBR_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3C_.exit ]
  %iter.sroa.10.0 = phi i32 [ 0, %_RNvMNtCs2EW9f0pCjTn_5alloc3vecINtB2_3VechE13with_capacityCs9CuNn8IFgV9_7kernels.exit ], [ %iter.sroa.10.1, %_RINvXsj_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechEINtNtNtNtCsfdHVUBLYipf_4core4iter6traits7collect6ExtendhE6extendINtNtNtBP_8adapters3map3MapINtNtB1P_3zip3ZipINtNtNtBR_5slice4iter4IterhEINtNtNtBR_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3C_.exit ]
  %_11.sroa.0.0 = phi i32 [ undef, %_RNvMNtCs2EW9f0pCjTn_5alloc3vecINtB2_3VechE13with_capacityCs9CuNn8IFgV9_7kernels.exit ], [ %_11.sroa.0.1, %_RINvXsj_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechEINtNtNtNtCsfdHVUBLYipf_4core4iter6traits7collect6ExtendhE6extendINtNtNtBP_8adapters3map3MapINtNtB1P_3zip3ZipINtNtNtBR_5slice4iter4IterhEINtNtNtBR_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3C_.exit ]
  %_11.sroa.8.0 = phi i32 [ undef, %_RNvMNtCs2EW9f0pCjTn_5alloc3vecINtB2_3VechE13with_capacityCs9CuNn8IFgV9_7kernels.exit ], [ %_11.sroa.8.1, %_RINvXsj_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechEINtNtNtNtCsfdHVUBLYipf_4core4iter6traits7collect6ExtendhE6extendINtNtNtBP_8adapters3map3MapINtNtB1P_3zip3ZipINtNtNtBR_5slice4iter4IterhEINtNtNtBR_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3C_.exit ]
  %_2.i.i = icmp eq i32 %iter.sroa.5.0, 0
  br i1 %_2.i.i, label %_RNvXs17_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_6ChunkshENtNtNtNtBa_4iter6traits8iterator8Iterator4nextCs9CuNn8IFgV9_7kernels.exit.i, label %bb2.i.i

bb2.i.i:                                          ; preds = %bb5
  %chunksz.i.i = tail call i32 @llvm.umin.i32(i32 %iter.sroa.5.0, i32 64)
  call void @llvm.assume(i1 true) [ "nonnull"(ptr %iter.sroa.0.0) ]
  %data.i.i.i.i = getelementptr inbounds nuw i8, ptr %iter.sroa.0.0, i32 %chunksz.i.i
  %len.i.i.i.i = sub nuw nsw i32 %iter.sroa.5.0, %chunksz.i.i
  br label %_RNvXs17_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_6ChunkshENtNtNtNtBa_4iter6traits8iterator8Iterator4nextCs9CuNn8IFgV9_7kernels.exit.i

_RNvXs17_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_6ChunkshENtNtNtNtBa_4iter6traits8iterator8Iterator4nextCs9CuNn8IFgV9_7kernels.exit.i: ; preds = %bb2.i.i, %bb5
  %iter.sroa.0.1 = phi ptr [ %iter.sroa.0.0, %bb5 ], [ %data.i.i.i.i, %bb2.i.i ]
  %iter.sroa.5.1 = phi i32 [ 0, %bb5 ], [ %len.i.i.i.i, %bb2.i.i ]
  %_0.sroa.3.0.i.i = phi i32 [ undef, %bb5 ], [ %chunksz.i.i, %bb2.i.i ]
  %_0.sroa.0.0.i.i = phi ptr [ null, %bb5 ], [ %iter.sroa.0.0, %bb2.i.i ]
  %.not.i = icmp eq ptr %_0.sroa.0.0.i.i, null
  br i1 %.not.i, label %_RNvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters9enumerateINtB4_9EnumerateINtNtNtBa_5slice4iter6ChunkshEENtNtNtB8_6traits8iterator8Iterator4nextCs9CuNn8IFgV9_7kernels.exit, label %bb6.i

bb6.i:                                            ; preds = %_RNvXs17_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_6ChunkshENtNtNtNtBa_4iter6traits8iterator8Iterator4nextCs9CuNn8IFgV9_7kernels.exit.i
  %_8.0.i = add i32 %iter.sroa.10.0, 1
  br label %_RNvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters9enumerateINtB4_9EnumerateINtNtNtBa_5slice4iter6ChunkshEENtNtNtB8_6traits8iterator8Iterator4nextCs9CuNn8IFgV9_7kernels.exit

_RNvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters9enumerateINtB4_9EnumerateINtNtNtBa_5slice4iter6ChunkshEENtNtNtB8_6traits8iterator8Iterator4nextCs9CuNn8IFgV9_7kernels.exit: ; preds = %_RNvXs17_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_6ChunkshENtNtNtNtBa_4iter6traits8iterator8Iterator4nextCs9CuNn8IFgV9_7kernels.exit.i, %bb6.i
  %iter.sroa.10.1 = phi i32 [ %_8.0.i, %bb6.i ], [ %iter.sroa.10.0, %_RNvXs17_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_6ChunkshENtNtNtNtBa_4iter6traits8iterator8Iterator4nextCs9CuNn8IFgV9_7kernels.exit.i ]
  %_11.sroa.0.1 = phi i32 [ %iter.sroa.10.0, %bb6.i ], [ %_11.sroa.0.0, %_RNvXs17_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_6ChunkshENtNtNtNtBa_4iter6traits8iterator8Iterator4nextCs9CuNn8IFgV9_7kernels.exit.i ]
  %_11.sroa.5.0 = phi ptr [ %_0.sroa.0.0.i.i, %bb6.i ], [ null, %_RNvXs17_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_6ChunkshENtNtNtNtBa_4iter6traits8iterator8Iterator4nextCs9CuNn8IFgV9_7kernels.exit.i ]
  %_11.sroa.8.1 = phi i32 [ %_0.sroa.3.0.i.i, %bb6.i ], [ %_11.sroa.8.0, %_RNvXs17_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_6ChunkshENtNtNtNtBa_4iter6traits8iterator8Iterator4nextCs9CuNn8IFgV9_7kernels.exit.i ]
  %.not = icmp eq ptr %_11.sroa.5.0, null
  br i1 %.not, label %bb9, label %bb8

bb8:                                              ; preds = %_RNvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters9enumerateINtB4_9EnumerateINtNtNtBa_5slice4iter6ChunkshEENtNtNtB8_6traits8iterator8Iterator4nextCs9CuNn8IFgV9_7kernels.exit
  %_0.i = add i32 %_11.sroa.0.1, %counter
  call void @llvm.lifetime.start.p0(ptr nonnull %out.i)
; call kernels::chacha20::block_words
  call void @_RNvNtCs9CuNn8IFgV9_7kernels8chacha2011block_words(ptr noalias nofree noundef sret([64 x i8]) align 4 captures(none) dereferenceable(64) %out.i, ptr noalias nofree noundef readonly captures(address, read_provenance) dereferenceable(32) %key, i32 noundef %_0.i, ptr noalias nofree noundef readonly captures(address, read_provenance) dereferenceable(12) %nonce) #30, !noalias !419
  call void @llvm.lifetime.start.p0(ptr nonnull %_21)
  call void @llvm.memcpy.p0.p0.i32(ptr noundef nonnull align 4 dereferenceable(64) %_22.sroa.7.0._21.sroa_idx, ptr noundef nonnull align 4 dereferenceable(64) %out.i, i32 64, i1 false)
  call void @llvm.lifetime.end.p0(ptr nonnull %out.i)
  %_6.i.i = getelementptr inbounds nuw i8, ptr %_11.sroa.5.0, i32 %_11.sroa.8.1
  store ptr %_11.sroa.5.0, ptr %_21, align 4, !alias.scope !422
  store ptr %_6.i.i, ptr %_22.sroa.4.0._21.sroa_idx, align 4, !alias.scope !422
  store i32 0, ptr %_22.sroa.5.0._21.sroa_idx, align 4, !alias.scope !422
  store i32 64, ptr %_22.sroa.6.0._21.sroa_idx, align 4, !alias.scope !422
  store i32 0, ptr %_22.sroa.8.0._21.sroa_idx, align 4, !alias.scope !422
  store i32 0, ptr %_22.sroa.9.0._21.sroa_idx, align 4, !alias.scope !422
  tail call void @llvm.experimental.noalias.scope.decl(metadata !426)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !429)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !431)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !434)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !436)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !439)
  %size.i.i.i.i.i.i = tail call i32 @llvm.umin.i32(i32 %_11.sroa.8.1, i32 64)
  %len.i.i.i.i1 = load i32, ptr %6, align 4, !alias.scope !441, !noalias !444, !noundef !46
  %self2.i.i.i.i = load i32, ptr %out, align 4, !range !50, !alias.scope !441, !noalias !444, !noundef !46
  %_9.i.i.i.i = sub i32 %self2.i.i.i.i, %len.i.i.i.i1
  %_7.i.i.i.i = icmp ugt i32 %size.i.i.i.i.i.i, %_9.i.i.i.i
  br i1 %_7.i.i.i.i, label %bb1.i.i.i.i, label %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels.exit.i.i.i, !prof !51

bb1.i.i.i.i:                                      ; preds = %bb8
; call <alloc::raw_vec::RawVecInner<_>>::reserve::do_reserve_and_handle::<alloc::alloc::Global>
  call void @_RINvNvMs5_NtCs2EW9f0pCjTn_5alloc7raw_vecINtB8_11RawVecInnerpE7reserve21do_reserve_and_handleNtNtBa_5alloc6GlobalECs9CuNn8IFgV9_7kernels(ptr noalias nofree noundef nonnull align 4 dereferenceable(12) %out, i32 noundef %len.i.i.i.i1, i32 noundef %size.i.i.i.i.i.i, i32 noundef 1, i32 noundef 1) #30, !noalias !444
  br label %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels.exit.i.i.i

_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels.exit.i.i.i: ; preds = %bb1.i.i.i.i, %bb8
  %_25.i.i.i = load ptr, ptr %5, align 4, !alias.scope !445, !noalias !444, !nonnull !46, !noundef !46
  %_26.i.i.i = load i32, ptr %6, align 4, !alias.scope !445, !noalias !444, !noundef !46
  tail call void @llvm.experimental.noalias.scope.decl(metadata !446)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !449)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !452)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !455)
  br label %bb6.i.i.i.i.i.i.i

bb6.i.i.i.i.i.i.i:                                ; preds = %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels.exit.i.i.i, %bb6.i.i.i.i.i.i.i
  %7 = phi i32 [ %8, %bb6.i.i.i.i.i.i.i ], [ %_26.i.i.i, %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels.exit.i.i.i ]
  %iter.sroa.0.05.i.i.i.i.i.i.i = phi i32 [ %_19.i.i.i.i.i.i.i, %bb6.i.i.i.i.i.i.i ], [ 0, %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels.exit.i.i.i ]
  %_19.i.i.i.i.i.i.i = add nuw nsw i32 %iter.sroa.0.05.i.i.i.i.i.i.i, 1
  %_3.i.i.i.i.i.i.i.i = getelementptr inbounds nuw i8, ptr %_11.sroa.5.0, i32 %iter.sroa.0.05.i.i.i.i.i.i.i
  %elem_ref.i.i.i.i.i.i.i.i = getelementptr inbounds nuw i8, ptr %_22.sroa.7.0._21.sroa_idx, i32 %iter.sroa.0.05.i.i.i.i.i.i.i
  %_0.i.i.i.i.i.i.i.i = load i8, ptr %elem_ref.i.i.i.i.i.i.i.i, align 1, !alias.scope !458, !noalias !461, !noundef !46
  tail call void @llvm.experimental.noalias.scope.decl(metadata !466)
  %_3.i.i.i.i.i.i.i.i.i.i = load i8, ptr %_3.i.i.i.i.i.i.i.i, align 1, !alias.scope !469, !noalias !474, !noundef !46
  %_0.i.i.i.i.i.i.i.i.i.i = xor i8 %_3.i.i.i.i.i.i.i.i.i.i, %_0.i.i.i.i.i.i.i.i
  %_3.i.i1.i.i.i.i.i.i.i.i = getelementptr inbounds nuw i8, ptr %_25.i.i.i, i32 %7
  store i8 %_0.i.i.i.i.i.i.i.i.i.i, ptr %_3.i.i1.i.i.i.i.i.i.i.i, align 1, !noalias !476
  %8 = add i32 %7, 1
  %exitcond.not.i.i.i.i.i.i.i = icmp eq i32 %_19.i.i.i.i.i.i.i, %size.i.i.i.i.i.i
  br i1 %exitcond.not.i.i.i.i.i.i.i, label %_RINvXsj_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechEINtNtNtNtCsfdHVUBLYipf_4core4iter6traits7collect6ExtendhE6extendINtNtNtBP_8adapters3map3MapINtNtB1P_3zip3ZipINtNtNtBR_5slice4iter4IterhEINtNtNtBR_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3C_.exit, label %bb6.i.i.i.i.i.i.i

_RINvXsj_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechEINtNtNtNtCsfdHVUBLYipf_4core4iter6traits7collect6ExtendhE6extendINtNtNtBP_8adapters3map3MapINtNtB1P_3zip3ZipINtNtNtBR_5slice4iter4IterhEINtNtNtBR_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3C_.exit: ; preds = %bb6.i.i.i.i.i.i.i
  store i32 %8, ptr %6, align 4, !alias.scope !445, !noalias !481
  call void @llvm.lifetime.end.p0(ptr nonnull %_21)
  br label %bb5

bb9:                                              ; preds = %_RNvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters9enumerateINtB4_9EnumerateINtNtNtBa_5slice4iter6ChunkshEENtNtNtB8_6traits8iterator8Iterator4nextCs9CuNn8IFgV9_7kernels.exit
  call void @llvm.memcpy.p0.p0.i32(ptr noundef nonnull align 4 dereferenceable(12) %_0, ptr noundef nonnull align 4 dereferenceable(12) %out, i32 12, i1 false)
  call void @llvm.lifetime.end.p0(ptr nonnull %out)
  ret void
}

; <kernels::q16::Q16Error as core::fmt::Display>::fmt
; Function Attrs: nounwind
define dso_local noundef zeroext i1 @_RNvXNtCs9CuNn8IFgV9_7kernels3q16NtB2_8Q16ErrorNtNtCsfdHVUBLYipf_4core3fmt7Display3fmt(ptr noalias nofree noundef readonly captures(none) dereferenceable(1) %self, ptr noalias nofree noundef align 4 dereferenceable(16) %f) unnamed_addr #1 !guid !492 {
start:
  %0 = load i8, ptr %self, align 1, !range !493, !noundef !46
  %1 = zext nneg i8 %0 to i32
  %switch.gep = getelementptr inbounds nuw i8, ptr @switch.table._RNvXNtCs9CuNn8IFgV9_7kernels3q16NtB2_8Q16ErrorNtNtCsfdHVUBLYipf_4core3fmt7Display3fmt, i32 %1
  %switch.load = load i8, ptr %switch.gep, align 1
  %switch.ext = zext i8 %switch.load to i32
  %2 = zext nneg i8 %0 to i32
  %switch.gep2 = getelementptr inbounds nuw [4 x i8], ptr @switch.table._RNvXNtCs9CuNn8IFgV9_7kernels3q16NtB2_8Q16ErrorNtNtCsfdHVUBLYipf_4core3fmt7Display3fmt.1, i32 %2
  %switch.load3 = load ptr, ptr %switch.gep2, align 4
; call <core::fmt::Formatter>::write_str
  %_0 = tail call noundef zeroext i1 @_RNvMsa_NtCsfdHVUBLYipf_4core3fmtNtB5_9Formatter9write_str(ptr noalias nofree noundef align 4 dereferenceable(16) %f, ptr noalias nofree noundef nonnull readonly captures(address, read_provenance) %switch.load3, i32 noundef %switch.ext) #30
  ret i1 %_0
}

; <alloc::vec::Vec<kernels::quant::Requant> as alloc::vec::spec_from_iter::SpecFromIter<kernels::quant::Requant, core::iter::adapters::map::Map<core::slice::iter::Iter<f32>, <kernels::quant::Requant>::per_channel::{closure#0}>>>::from_iter
; Function Attrs: nounwind
define dso_local void @_RNvXNtNtCs2EW9f0pCjTn_5alloc3vec14spec_from_iterINtB4_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantEINtB2_12SpecFromIterBU_INtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB25_5slice4iter4IterfENCNvMBW_BU_11per_channel0EE9from_iterBY_(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([12 x i8]) align 4 captures(none) dereferenceable(12) %_0, ptr noalias nofree noundef readonly align 4 captures(none) dead_on_return dereferenceable(16) %iterator) unnamed_addr #1 !guid !494 {
start:
  %vector.i = alloca [12 x i8], align 4
  tail call void @llvm.experimental.noalias.scope.decl(metadata !495)
  call void @llvm.lifetime.start.p0(ptr nonnull %vector.i), !noalias !498
  %0 = getelementptr inbounds nuw i8, ptr %iterator, i32 4
  %_5.i.i.i = load ptr, ptr %0, align 4, !alias.scope !500, !noalias !505, !nonnull !46, !noundef !46
  %subtracted.i.i.i = load ptr, ptr %iterator, align 4, !alias.scope !500, !noalias !505, !nonnull !46, !noundef !46
  %1 = ptrtoint ptr %_5.i.i.i to i32
  %2 = ptrtoint ptr %subtracted.i.i.i to i32
  %3 = sub nuw i32 %1, %2
  %4 = lshr exact i32 %3, 2
  %_32.0.i.i.i = shl i32 %3, 1
  %_32.1.i.i.i = icmp ugt i32 %3, 2147483644
  %_37.not.i.i.i = icmp ugt i32 %_32.0.i.i.i, 2147483644
  %or.cond.i.i.i = or i1 %_32.1.i.i.i, %_37.not.i.i.i
  br i1 %or.cond.i.i.i, label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i, label %bb15.i.i.i, !prof !306

bb15.i.i.i:                                       ; preds = %start
  %5 = icmp eq i32 %_32.0.i.i.i, 0
  br i1 %5, label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i, label %bb3.i.i.i

bb3.i.i.i:                                        ; preds = %bb15.i.i.i
; call __rustc::__rust_no_alloc_shim_is_unstable_v2
  tail call void @_RNvCs5WqGp7zLRnA_7___rustc35___rust_no_alloc_shim_is_unstable_v2() #30, !noalias !508
; call __rustc::__rust_alloc
  %6 = tail call noundef align 4 ptr @_RNvCs5WqGp7zLRnA_7___rustc12___rust_alloc(i32 noundef range(i32 0, -2147483648) %_32.0.i.i.i, i32 noundef range(i32 1, -2147483647) 4) #30, !noalias !508
  %7 = icmp eq ptr %6, null
  br i1 %7, label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i, label %bb10.i.i.i

bb10.i.i.i:                                       ; preds = %bb3.i.i.i
  %8 = ptrtoint ptr %6 to i32
  br label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i

_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i: ; preds = %bb10.i.i.i, %bb3.i.i.i, %bb15.i.i.i, %start
  %_4.sroa.13.0.i.i = phi i32 [ %8, %bb10.i.i.i ], [ %_32.0.i.i.i, %bb3.i.i.i ], [ undef, %start ], [ 4, %bb15.i.i.i ]
  %_4.sroa.7.0.i.i = phi i32 [ %4, %bb10.i.i.i ], [ 4, %bb3.i.i.i ], [ 0, %start ], [ 0, %bb15.i.i.i ]
  %_4.sroa.0.0.i.i = phi i1 [ false, %bb10.i.i.i ], [ true, %bb3.i.i.i ], [ true, %start ], [ false, %bb15.i.i.i ]
  br i1 %_4.sroa.0.0.i.i, label %bb3.i.i, label %_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec21spec_from_iter_nestedINtB6_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantEINtB4_18SpecFromIterNestedB13_INtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB2l_5slice4iter4IterfENCNvMB15_B13_11per_channel0EE9from_iterB17_.exit, !prof !51

bb3.i.i:                                          ; preds = %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i
; call alloc::raw_vec::handle_error
  tail call void @_RNvNtCs2EW9f0pCjTn_5alloc7raw_vec12handle_error(i32 noundef %_4.sroa.7.0.i.i, i32 %_4.sroa.13.0.i.i) #31, !noalias !498
  unreachable

_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec21spec_from_iter_nestedINtB6_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantEINtB4_18SpecFromIterNestedB13_INtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB2l_5slice4iter4IterfENCNvMB15_B13_11per_channel0EE9from_iterB17_.exit: ; preds = %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i.i
  %9 = inttoptr i32 %_4.sroa.13.0.i.i to ptr
  %_7.i.i = icmp samesign ule i32 %4, %_4.sroa.7.0.i.i
  tail call void @llvm.assume(i1 %_7.i.i)
  store i32 %_4.sroa.7.0.i.i, ptr %vector.i, align 4, !noalias !498
  %10 = getelementptr inbounds nuw i8, ptr %vector.i, i32 4
  store ptr %9, ptr %10, align 4, !noalias !498
  %11 = getelementptr inbounds nuw i8, ptr %vector.i, i32 8
  store i32 0, ptr %11, align 4, !noalias !498
; call <alloc::vec::Vec<kernels::quant::Requant>>::extend_trusted::<core::iter::adapters::map::Map<core::slice::iter::Iter<f32>, <kernels::quant::Requant>::per_channel::{closure#0}>>
  call void @_RINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB1K_5slice4iter4IterfENCNvMBI_BG_11per_channel0EEBK_(ptr noalias nofree noundef align 4 dereferenceable(12) %vector.i, ptr noalias nofree noundef readonly align 4 captures(address) dereferenceable(16) %iterator) #30, !noalias !511
  call void @llvm.memcpy.p0.p0.i32(ptr noundef nonnull align 4 dereferenceable(12) %_0, ptr noundef nonnull align 4 dereferenceable(12) %vector.i, i32 12, i1 false), !noalias !495
  call void @llvm.lifetime.end.p0(ptr nonnull %vector.i), !noalias !498
  ret void
}

; <&core::num::error::IntErrorKind as core::fmt::Debug>::fmt
; Function Attrs: nounwind
define dso_local noundef zeroext i1 @_RNvXs1g_NtCsfdHVUBLYipf_4core3fmtRNtNtNtB8_3num5error12IntErrorKindNtB6_5Debug3fmtCs9CuNn8IFgV9_7kernels(ptr noalias nofree noundef readonly align 4 captures(none) dereferenceable(4) %self, ptr noalias nofree noundef align 4 dereferenceable(16) %f) unnamed_addr #1 !guid !512 {
start:
  %_3 = load ptr, ptr %self, align 4, !nonnull !46, !noundef !46
  tail call void @llvm.experimental.noalias.scope.decl(metadata !513)
  %0 = load i8, ptr %_3, align 1, !range !516, !alias.scope !513, !noalias !517, !noundef !46
  %1 = zext nneg i8 %0 to i32
  %switch.gep = getelementptr inbounds nuw i8, ptr @switch.table._RNvXs1g_NtCsfdHVUBLYipf_4core3fmtRNtNtNtB8_3num5error12IntErrorKindNtB6_5Debug3fmtCs9CuNn8IFgV9_7kernels, i32 %1
  %switch.load = load i8, ptr %switch.gep, align 1
  %switch.ext = zext i8 %switch.load to i32
  %2 = zext nneg i8 %0 to i32
  %switch.gep1 = getelementptr inbounds nuw [4 x i8], ptr @switch.table._RNvXs1g_NtCsfdHVUBLYipf_4core3fmtRNtNtNtB8_3num5error12IntErrorKindNtB6_5Debug3fmtCs9CuNn8IFgV9_7kernels.2, i32 %2
  %switch.load2 = load ptr, ptr %switch.gep1, align 4
; call <core::fmt::Formatter>::write_str
  %_0.i = tail call noundef zeroext i1 @_RNvMsa_NtCsfdHVUBLYipf_4core3fmtNtB5_9Formatter9write_str(ptr noalias nofree noundef nonnull align 4 dereferenceable(16) %f, ptr noalias nofree noundef nonnull readonly captures(address, read_provenance) %switch.load2, i32 noundef %switch.ext) #30, !noalias !513
  ret i1 %_0.i
}

; <&() as core::fmt::Debug>::fmt
; Function Attrs: nounwind
define dso_local noundef zeroext i1 @_RNvXs1g_NtCsfdHVUBLYipf_4core3fmtRuNtB6_5Debug3fmtCs9CuNn8IFgV9_7kernels(ptr noalias nofree readonly align 4 captures(none) %self, ptr noalias nofree noundef align 4 dereferenceable(16) %f) unnamed_addr #1 !guid !519 {
start:
; call <core::fmt::Formatter>::pad
  %_0.i = tail call noundef zeroext i1 @_RNvMsa_NtCsfdHVUBLYipf_4core3fmtNtB5_9Formatter3pad(ptr noalias nofree noundef nonnull align 4 dereferenceable(16) %f, ptr noalias nofree noundef nonnull readonly captures(address, read_provenance) @alloc_ae6dc619079e3c3b08144a35532ecff7, i32 noundef 2) #30
  ret i1 %_0.i
}

; <core::num::error::TryFromIntError as core::fmt::Debug>::fmt
; Function Attrs: inlinehint nounwind
define internal noundef zeroext i1 @_RNvXs5_NtNtCsfdHVUBLYipf_4core3num5errorNtB5_15TryFromIntErrorNtNtB9_3fmt5Debug3fmt(ptr noalias nofree noundef readonly captures(address, read_provenance) dereferenceable(1) %self, ptr noalias nofree noundef align 4 dereferenceable(16) %f) unnamed_addr #17 !guid !520 {
start:
  %_5 = alloca [4 x i8], align 4
  call void @llvm.lifetime.start.p0(ptr nonnull %_5)
  store ptr %self, ptr %_5, align 4
; call <core::fmt::Formatter>::debug_tuple_field1_finish
  %_0 = call noundef zeroext i1 @_RNvMsa_NtCsfdHVUBLYipf_4core3fmtNtB5_9Formatter25debug_tuple_field1_finish(ptr noalias nofree noundef align 4 dereferenceable(16) %f, ptr noalias nofree noundef nonnull readonly captures(address, read_provenance) @alloc_5cb263f26a5d50117adfcc5c7225745e, i32 noundef 15, ptr noundef nonnull %_5, ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16) @vtable.2) #30
  call void @llvm.lifetime.end.p0(ptr nonnull %_5)
  ret i1 %_0
}

; <i64 as core::fmt::Debug>::fmt
; Function Attrs: inlinehint nounwind
define internal noundef zeroext i1 @_RNvXsR_NtNtCsfdHVUBLYipf_4core3fmt3numxNtB7_5Debug3fmt(ptr noalias nofree noundef readonly align 8 captures(address, read_provenance) dereferenceable(8) %self, ptr noalias nofree noundef align 4 dereferenceable(16) %f) unnamed_addr #17 !guid !521 {
start:
  %0 = getelementptr inbounds nuw i8, ptr %f, i32 8
  %_6 = load i32, ptr %0, align 4, !noundef !46
  %_5 = and i32 %_6, 33554432
  %_3.not = icmp eq i32 %_5, 0
  br i1 %_3.not, label %bb2, label %bb1

bb2:                                              ; preds = %start
  %_7 = and i32 %_6, 67108864
  %_4.not = icmp eq i32 %_7, 0
  br i1 %_4.not, label %bb4, label %bb3

bb1:                                              ; preds = %start
; call <i64 as core::fmt::LowerHex>::fmt
  %1 = tail call noundef zeroext i1 @_RNvXsD_NtNtCsfdHVUBLYipf_4core3fmt3numxNtB7_8LowerHex3fmt(ptr noalias nofree noundef readonly align 8 captures(address, read_provenance) dereferenceable(8) %self, ptr noalias nofree noundef align 4 dereferenceable(16) %f) #30
  br label %bb6

bb4:                                              ; preds = %bb2
; call <i64 as core::fmt::Display>::fmt
  %2 = tail call noundef zeroext i1 @_RNvXsj_NtNtNtCsfdHVUBLYipf_4core3fmt3num3impxNtB9_7Display3fmt(ptr noalias nofree noundef readonly align 8 captures(address, read_provenance) dereferenceable(8) %self, ptr noalias nofree noundef align 4 dereferenceable(16) %f) #30
  br label %bb6

bb3:                                              ; preds = %bb2
; call <i64 as core::fmt::UpperHex>::fmt
  %3 = tail call noundef zeroext i1 @_RNvXsF_NtNtCsfdHVUBLYipf_4core3fmt3numxNtB7_8UpperHex3fmt(ptr noalias nofree noundef readonly align 8 captures(address, read_provenance) dereferenceable(8) %self, ptr noalias nofree noundef align 4 dereferenceable(16) %f) #30
  br label %bb6

bb6:                                              ; preds = %bb4, %bb3, %bb1
  %_0.sroa.0.0.in = phi i1 [ %1, %bb1 ], [ %3, %bb3 ], [ %2, %bb4 ]
  ret i1 %_0.sroa.0.0.in
}

; <alloc::vec::Vec<kernels::quant::Requant> as alloc::vec::spec_extend::SpecExtend<kernels::quant::Requant, core::iter::adapters::map::Map<core::slice::iter::Iter<f32>, <kernels::quant::Requant>::per_channel::{closure#0}>>>::spec_extend
; Function Attrs: nounwind
define dso_local void @_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec11spec_extendINtB6_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantEINtB4_10SpecExtendBT_INtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB22_5slice4iter4IterfENCNvMBV_BT_11per_channel0EE11spec_extendBX_(ptr noalias nofree noundef align 4 captures(none) dereferenceable(12) %self, ptr noalias nofree noundef readonly align 4 captures(none) dead_on_return dereferenceable(16) %iterator) unnamed_addr #1 !guid !522 {
start:
; call <alloc::vec::Vec<kernels::quant::Requant>>::extend_trusted::<core::iter::adapters::map::Map<core::slice::iter::Iter<f32>, <kernels::quant::Requant>::per_channel::{closure#0}>>
  tail call void @_RINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB1K_5slice4iter4IterfENCNvMBI_BG_11per_channel0EEBK_(ptr noalias nofree noundef align 4 dereferenceable(12) %self, ptr noalias nofree noundef readonly align 4 captures(address) dereferenceable(16) %iterator) #30
  ret void
}

; <alloc::vec::Vec<u8> as alloc::vec::spec_extend::SpecExtend<u8, core::iter::adapters::map::Map<core::iter::adapters::zip::Zip<core::slice::iter::Iter<u8>, core::array::iter::IntoIter<u8, 64>>, kernels::chacha20::encrypt::{closure#0}>>>::spec_extend
; Function Attrs: nounwind
define dso_local void @_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec11spec_extendINtB6_3VechEINtB4_10SpecExtendhINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB1j_3zip3ZipINtNtNtB1n_5slice4iter4IterhEINtNtNtB1n_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE11spec_extendB3v_(ptr noalias nofree noundef align 4 captures(none) dereferenceable(12) %self, ptr noalias nofree noundef readonly align 4 captures(none) dead_on_return dereferenceable(88) %iterator) unnamed_addr #1 !guid !523 {
start:
  tail call void @llvm.experimental.noalias.scope.decl(metadata !524)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !527)
  %0 = getelementptr inbounds nuw i8, ptr %iterator, i32 4
  %_5.i.i.i.i.i.i = load ptr, ptr %0, align 4, !alias.scope !529, !noalias !540, !nonnull !46, !noundef !46
  %subtracted.i.i.i.i.i.i = load ptr, ptr %iterator, align 4, !alias.scope !529, !noalias !540, !nonnull !46, !noundef !46
  %1 = ptrtoint ptr %_5.i.i.i.i.i.i to i32
  %2 = ptrtoint ptr %subtracted.i.i.i.i.i.i to i32
  %3 = sub nuw i32 %1, %2
  %_6.i.i.i.i = getelementptr inbounds nuw i8, ptr %iterator, i32 8
  %4 = getelementptr inbounds nuw i8, ptr %iterator, i32 12
  %_6.i.i.i.i.i.i = load i32, ptr %4, align 4, !alias.scope !545, !noalias !550, !noundef !46
  %_7.i.i.i.i.i.i = load i32, ptr %_6.i.i.i.i, align 4, !alias.scope !545, !noalias !550, !noundef !46
  %_4.i.i.i.i.i.i = sub nuw i32 %_6.i.i.i.i.i.i, %_7.i.i.i.i.i.i
  %size.i.i.i.i = tail call i32 @llvm.umin.i32(i32 %3, i32 %_4.i.i.i.i.i.i)
  %5 = getelementptr inbounds nuw i8, ptr %self, i32 8
  %len.i.i = load i32, ptr %5, align 4, !alias.scope !552, !noalias !527, !noundef !46
  %self2.i.i = load i32, ptr %self, align 4, !range !50, !alias.scope !552, !noalias !527, !noundef !46
  %_9.i.i = sub i32 %self2.i.i, %len.i.i
  %_7.i.i = icmp ugt i32 %size.i.i.i.i, %_9.i.i
  br i1 %_7.i.i, label %bb1.i.i, label %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels.exit.i, !prof !51

bb1.i.i:                                          ; preds = %start
; call <alloc::raw_vec::RawVecInner<_>>::reserve::do_reserve_and_handle::<alloc::alloc::Global>
  tail call void @_RINvNvMs5_NtCs2EW9f0pCjTn_5alloc7raw_vecINtB8_11RawVecInnerpE7reserve21do_reserve_and_handleNtNtBa_5alloc6GlobalECs9CuNn8IFgV9_7kernels(ptr noalias nofree noundef align 4 dereferenceable(12) %self, i32 noundef %len.i.i, i32 noundef %size.i.i.i.i, i32 noundef 1, i32 noundef 1) #30, !noalias !527
  br label %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels.exit.i

_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels.exit.i: ; preds = %bb1.i.i, %start
  %6 = getelementptr inbounds nuw i8, ptr %self, i32 4
  %_25.i = load ptr, ptr %6, align 4, !alias.scope !524, !noalias !527, !nonnull !46, !noundef !46
  %_26.i = load i32, ptr %5, align 4, !alias.scope !524, !noalias !527, !noundef !46
  tail call void @llvm.experimental.noalias.scope.decl(metadata !555)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !558)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !561)
  tail call void @llvm.experimental.noalias.scope.decl(metadata !564)
  %_154.not.i.i.i.i.i = icmp eq i32 %size.i.i.i.i, 0
  br i1 %_154.not.i.i.i.i.i, label %_RINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB13_3zip3ZipINtNtNtB17_5slice4iter4IterhEINtNtNtB17_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3f_.exit, label %bb6.lr.ph.i.i.i.i.i

bb6.lr.ph.i.i.i.i.i:                              ; preds = %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels.exit.i
  %7 = getelementptr inbounds nuw i8, ptr %iterator, i32 80
  %_24.i.i.i.i.i = load i32, ptr %7, align 4, !alias.scope !567, !noalias !568, !noundef !46
  %slice.0.i.i.i.i.i.i = getelementptr inbounds nuw i8, ptr %iterator, i32 16
  %_20.i.i.i.i.i.i = getelementptr inbounds nuw i8, ptr %slice.0.i.i.i.i.i.i, i32 %_7.i.i.i.i.i.i
  br label %bb6.i.i.i.i.i

bb6.i.i.i.i.i:                                    ; preds = %bb6.i.i.i.i.i, %bb6.lr.ph.i.i.i.i.i
  %8 = phi i32 [ %_26.i, %bb6.lr.ph.i.i.i.i.i ], [ %9, %bb6.i.i.i.i.i ]
  %iter.sroa.0.05.i.i.i.i.i = phi i32 [ 0, %bb6.lr.ph.i.i.i.i.i ], [ %_19.i.i.i.i.i, %bb6.i.i.i.i.i ]
  %_19.i.i.i.i.i = add nuw i32 %iter.sroa.0.05.i.i.i.i.i, 1
  %idx.i.i.i.i.i = add i32 %iter.sroa.0.05.i.i.i.i.i, %_24.i.i.i.i.i
  %_3.i.i.i.i.i.i = getelementptr inbounds nuw i8, ptr %subtracted.i.i.i.i.i.i, i32 %idx.i.i.i.i.i
  %elem_ref.i.i.i.i.i.i = getelementptr inbounds nuw i8, ptr %_20.i.i.i.i.i.i, i32 %idx.i.i.i.i.i
  %_0.i.i.i.i.i.i = load i8, ptr %elem_ref.i.i.i.i.i.i, align 1, !alias.scope !573, !noalias !568, !noundef !46
  tail call void @llvm.experimental.noalias.scope.decl(metadata !576)
  %_3.i.i.i.i.i.i.i.i = load i8, ptr %_3.i.i.i.i.i.i, align 1, !alias.scope !579, !noalias !584, !noundef !46
  %_0.i.i.i.i.i.i.i.i = xor i8 %_3.i.i.i.i.i.i.i.i, %_0.i.i.i.i.i.i
  %_3.i.i1.i.i.i.i.i.i = getelementptr inbounds nuw i8, ptr %_25.i, i32 %8
  store i8 %_0.i.i.i.i.i.i.i.i, ptr %_3.i.i1.i.i.i.i.i.i, align 1, !noalias !586
  %9 = add i32 %8, 1
  %exitcond.not.i.i.i.i.i = icmp eq i32 %_19.i.i.i.i.i, %size.i.i.i.i
  br i1 %exitcond.not.i.i.i.i.i, label %_RINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB13_3zip3ZipINtNtNtB17_5slice4iter4IterhEINtNtNtB17_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3f_.exit, label %bb6.i.i.i.i.i

_RINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB13_3zip3ZipINtNtNtB17_5slice4iter4IterhEINtNtNtB17_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3f_.exit: ; preds = %bb6.i.i.i.i.i, %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels.exit.i
  %_5.sroa.4.0.i.i.i = phi i32 [ %_26.i, %_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels.exit.i ], [ %9, %bb6.i.i.i.i.i ]
  store i32 %_5.sroa.4.0.i.i.i, ptr %5, align 4, !alias.scope !524, !noalias !591
  ret void
}

; <alloc::vec::Vec<kernels::quant::Requant> as alloc::vec::spec_from_iter_nested::SpecFromIterNested<kernels::quant::Requant, core::iter::adapters::map::Map<core::slice::iter::Iter<f32>, <kernels::quant::Requant>::per_channel::{closure#0}>>>::from_iter
; Function Attrs: nounwind
define dso_local void @_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec21spec_from_iter_nestedINtB6_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantEINtB4_18SpecFromIterNestedB13_INtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB2l_5slice4iter4IterfENCNvMB15_B13_11per_channel0EE9from_iterB17_(ptr dead_on_unwind noalias nofree noundef writable writeonly sret([12 x i8]) align 4 captures(none) dereferenceable(12) %_0, ptr noalias nofree noundef readonly align 4 captures(none) dead_on_return dereferenceable(16) %iterator) unnamed_addr #1 !guid !602 {
start:
  %vector = alloca [12 x i8], align 4
  call void @llvm.lifetime.start.p0(ptr nonnull %vector)
  %0 = getelementptr inbounds nuw i8, ptr %iterator, i32 4
  %_5.i.i = load ptr, ptr %0, align 4, !alias.scope !603, !noalias !608, !nonnull !46, !noundef !46
  %subtracted.i.i = load ptr, ptr %iterator, align 4, !alias.scope !603, !noalias !608, !nonnull !46, !noundef !46
  %1 = ptrtoint ptr %_5.i.i to i32
  %2 = ptrtoint ptr %subtracted.i.i to i32
  %3 = sub nuw i32 %1, %2
  %4 = lshr exact i32 %3, 2
  %_32.0.i.i = shl i32 %3, 1
  %_32.1.i.i = icmp ugt i32 %3, 2147483644
  %_37.not.i.i = icmp ugt i32 %_32.0.i.i, 2147483644
  %or.cond.i.i = or i1 %_32.1.i.i, %_37.not.i.i
  br i1 %or.cond.i.i, label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i, label %bb15.i.i, !prof !306

bb15.i.i:                                         ; preds = %start
  %5 = icmp eq i32 %_32.0.i.i, 0
  br i1 %5, label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i, label %bb3.i.i

bb3.i.i:                                          ; preds = %bb15.i.i
; call __rustc::__rust_no_alloc_shim_is_unstable_v2
  tail call void @_RNvCs5WqGp7zLRnA_7___rustc35___rust_no_alloc_shim_is_unstable_v2() #30, !noalias !611
; call __rustc::__rust_alloc
  %6 = tail call noundef align 4 ptr @_RNvCs5WqGp7zLRnA_7___rustc12___rust_alloc(i32 noundef range(i32 0, -2147483648) %_32.0.i.i, i32 noundef range(i32 1, -2147483647) 4) #30, !noalias !611
  %7 = icmp eq ptr %6, null
  br i1 %7, label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i, label %bb10.i.i

bb10.i.i:                                         ; preds = %bb3.i.i
  %8 = ptrtoint ptr %6 to i32
  br label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i

_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i: ; preds = %bb10.i.i, %bb3.i.i, %bb15.i.i, %start
  %_4.sroa.13.0.i = phi i32 [ %8, %bb10.i.i ], [ %_32.0.i.i, %bb3.i.i ], [ undef, %start ], [ 4, %bb15.i.i ]
  %_4.sroa.7.0.i = phi i32 [ %4, %bb10.i.i ], [ 4, %bb3.i.i ], [ 0, %start ], [ 0, %bb15.i.i ]
  %_4.sroa.0.0.i = phi i1 [ false, %bb10.i.i ], [ true, %bb3.i.i ], [ true, %start ], [ false, %bb15.i.i ]
  br i1 %_4.sroa.0.0.i, label %bb3.i, label %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner16with_capacity_inCs9CuNn8IFgV9_7kernels.exit, !prof !51

bb3.i:                                            ; preds = %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i
; call alloc::raw_vec::handle_error
  tail call void @_RNvNtCs2EW9f0pCjTn_5alloc7raw_vec12handle_error(i32 noundef %_4.sroa.7.0.i, i32 %_4.sroa.13.0.i) #31
  unreachable

_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner16with_capacity_inCs9CuNn8IFgV9_7kernels.exit: ; preds = %_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels.exit.i
  %9 = inttoptr i32 %_4.sroa.13.0.i to ptr
  %_7.i = icmp samesign ule i32 %4, %_4.sroa.7.0.i
  tail call void @llvm.assume(i1 %_7.i)
  store i32 %_4.sroa.7.0.i, ptr %vector, align 4
  %10 = getelementptr inbounds nuw i8, ptr %vector, i32 4
  store ptr %9, ptr %10, align 4
  %11 = getelementptr inbounds nuw i8, ptr %vector, i32 8
  store i32 0, ptr %11, align 4
; call <alloc::vec::Vec<kernels::quant::Requant>>::extend_trusted::<core::iter::adapters::map::Map<core::slice::iter::Iter<f32>, <kernels::quant::Requant>::per_channel::{closure#0}>>
  call void @_RINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB1K_5slice4iter4IterfENCNvMBI_BG_11per_channel0EEBK_(ptr noalias nofree noundef align 4 dereferenceable(12) %vector, ptr noalias nofree noundef readonly align 4 captures(address) dereferenceable(16) %iterator) #30
  call void @llvm.memcpy.p0.p0.i32(ptr noundef nonnull align 4 dereferenceable(12) %_0, ptr noundef nonnull align 4 dereferenceable(12) %vector, i32 12, i1 false)
  call void @llvm.lifetime.end.p0(ptr nonnull %vector)
  ret void
}

; <core::array::iter::IntoIter<u8, 64> as core::iter::adapters::zip::TrustedRandomAccessNoCoerce>::size
; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: read)
define dso_local noundef i32 @_RNvYINtNtNtCsfdHVUBLYipf_4core5array4iter8IntoIterhKj40_ENtNtNtNtB9_4iter8adapters3zip27TrustedRandomAccessNoCoerce4sizeCs9CuNn8IFgV9_7kernels(ptr noalias nofree noundef readonly align 4 captures(none) dereferenceable(72) %self) unnamed_addr #10 !guid !614 {
start:
  %0 = getelementptr inbounds nuw i8, ptr %self, i32 4
  %_6.i = load i32, ptr %0, align 4, !alias.scope !615, !noalias !618, !noundef !46
  %_7.i = load i32, ptr %self, align 4, !alias.scope !615, !noalias !618, !noundef !46
  %_4.i = sub nuw i32 %_6.i, %_7.i
  ret i32 %_4.i
}

; <core::slice::iter::Iter<u8> as core::iter::adapters::zip::TrustedRandomAccessNoCoerce>::size
; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: read)
define dso_local noundef i32 @_RNvYINtNtNtCsfdHVUBLYipf_4core5slice4iter4IterhENtNtNtNtB9_4iter8adapters3zip27TrustedRandomAccessNoCoerce4sizeCs9CuNn8IFgV9_7kernels(ptr noalias nofree noundef readonly align 4 captures(none) dereferenceable(8) %self) unnamed_addr #10 !guid !620 {
start:
  %0 = getelementptr inbounds nuw i8, ptr %self, i32 4
  %_5.i = load ptr, ptr %0, align 4, !alias.scope !621, !noalias !624, !nonnull !46, !noundef !46
  %subtracted.i = load ptr, ptr %self, align 4, !alias.scope !621, !noalias !624, !nonnull !46, !noundef !46
  %1 = ptrtoint ptr %_5.i to i32
  %2 = ptrtoint ptr %subtracted.i to i32
  %3 = sub nuw i32 %1, %2
  ret i32 %3
}

; Function Attrs: mustprogress nocallback nofree nosync nounwind willreturn memory(argmem: readwrite)
declare void @llvm.lifetime.start.p0(ptr captures(none)) #18

; Function Attrs: mustprogress nocallback nofree nosync nounwind willreturn memory(argmem: readwrite)
declare void @llvm.lifetime.end.p0(ptr captures(none)) #18

; Function Attrs: mustprogress nocallback nofree nosync nounwind willreturn memory(inaccessiblemem: write)
declare void @llvm.assume(i1 noundef) #19

; Function Attrs: mustprogress nocallback nofree nosync nounwind willreturn memory(argmem: readwrite)
declare void @llvm.memcpy.p0.p0.i32(ptr noalias writeonly captures(none), ptr noalias readonly captures(none), i32, i1 immarg) #18

; core::panicking::panic_fmt
; Function Attrs: cold noinline noreturn nounwind
declare dso_local void @_RNvNtCsfdHVUBLYipf_4core9panicking9panic_fmt(ptr noundef nonnull, ptr noundef nonnull, ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16)) unnamed_addr #20

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.fshl.i32(i32, i32, i32) #21

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i16 @llvm.fshl.i16(i16, i16, i16) #21

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.fshr.i32(i32, i32, i32) #21

; core::slice::copy_from_slice_impl::len_mismatch_fail
; Function Attrs: cold noinline noreturn nounwind
declare dso_local void @_RNvNvNtCsfdHVUBLYipf_4core5slice20copy_from_slice_impl17len_mismatch_fail(i32 noundef, i32 noundef, ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16)) unnamed_addr #20

; alloc::raw_vec::handle_error
; Function Attrs: cold minsize noreturn nounwind optsize
declare dso_local void @_RNvNtCs2EW9f0pCjTn_5alloc7raw_vec12handle_error(i32 noundef range(i32 0, -2147483647), i32) unnamed_addr #22

; core::panicking::panic
; Function Attrs: cold noinline noreturn nounwind
declare dso_local void @_RNvNtCsfdHVUBLYipf_4core9panicking5panic(ptr noalias nofree noundef nonnull readonly captures(address, read_provenance), i32 noundef, ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16)) unnamed_addr #20

; core::panicking::panic_bounds_check
; Function Attrs: cold minsize noinline noreturn nounwind optsize
declare dso_local void @_RNvNtCsfdHVUBLYipf_4core9panicking18panic_bounds_check(i32 noundef, i32 noundef, ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16)) unnamed_addr #23

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare double @llvm.copysign.f64(double, double) #21

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare double @llvm.fabs.f64(double) #21

; core::result::unwrap_failed
; Function Attrs: cold noinline noreturn nounwind
declare dso_local void @_RNvNtCsfdHVUBLYipf_4core6result13unwrap_failed(ptr noalias nofree noundef nonnull readonly captures(address, read_provenance), i32 noundef, ptr noundef nonnull, ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16), ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16)) unnamed_addr #20

; __rustc::__rust_realloc
; Function Attrs: nounwind allockind("realloc,aligned") allocsize(3)
declare dso_local noalias noundef ptr @_RNvCs5WqGp7zLRnA_7___rustc14___rust_realloc(ptr allocptr noundef nonnull, i32 noundef, i32 allocalign noundef range(i32 1, -2147483647), i32 noundef) unnamed_addr #24

; __rustc::__rust_no_alloc_shim_is_unstable_v2
; Function Attrs: nounwind
declare dso_local void @_RNvCs5WqGp7zLRnA_7___rustc35___rust_no_alloc_shim_is_unstable_v2() unnamed_addr #1

; __rustc::__rust_alloc
; Function Attrs: nounwind allockind("alloc,uninitialized,aligned") allocsize(0)
declare dso_local noalias noundef ptr @_RNvCs5WqGp7zLRnA_7___rustc12___rust_alloc(i32 noundef, i32 allocalign noundef range(i32 1, -2147483647)) unnamed_addr #25

; __rustc::__rust_alloc_zeroed
; Function Attrs: nounwind allockind("alloc,zeroed,aligned") allocsize(0)
declare dso_local noalias noundef ptr @_RNvCs5WqGp7zLRnA_7___rustc19___rust_alloc_zeroed(i32 noundef, i32 allocalign noundef range(i32 1, -2147483647)) unnamed_addr #26

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare { i32, i1 } @llvm.sadd.with.overflow.i32(i32, i32) #21

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare { i32, i1 } @llvm.ssub.with.overflow.i32(i32, i32) #21

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare { i32, i1 } @llvm.umul.with.overflow.i32(i32, i32) #21

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.umax.i32(i32, i32) #21

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i64 @llvm.fptosi.sat.i64.f64(double) #21

; <core::fmt::Formatter>::write_str
; Function Attrs: nounwind
declare dso_local noundef zeroext i1 @_RNvMsa_NtCsfdHVUBLYipf_4core3fmtNtB5_9Formatter9write_str(ptr noalias nofree noundef align 4 dereferenceable(16), ptr noalias nofree noundef nonnull readonly captures(address, read_provenance), i32 noundef) unnamed_addr #1

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.umin.i32(i32, i32) #21

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i8 @llvm.smax.i8(i8, i8) #21

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i8 @llvm.smin.i8(i8, i8) #21

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.smax.i32(i32, i32) #21

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.smin.i32(i32, i32) #21

; <core::fmt::Formatter>::debug_tuple_field1_finish
; Function Attrs: nounwind
declare dso_local noundef zeroext i1 @_RNvMsa_NtCsfdHVUBLYipf_4core3fmtNtB5_9Formatter25debug_tuple_field1_finish(ptr noalias nofree noundef align 4 dereferenceable(16), ptr noalias nofree noundef nonnull readonly captures(address, read_provenance), i32 noundef, ptr noundef nonnull, ptr noalias nofree noundef readonly align 4 captures(address, read_provenance) dereferenceable(16)) unnamed_addr #1

; <i64 as core::fmt::Display>::fmt
; Function Attrs: nounwind
declare dso_local noundef zeroext i1 @_RNvXsj_NtNtNtCsfdHVUBLYipf_4core3fmt3num3impxNtB9_7Display3fmt(ptr noalias nofree noundef readonly align 8 captures(address, read_provenance) dereferenceable(8), ptr noalias nofree noundef align 4 dereferenceable(16)) unnamed_addr #1

; <i64 as core::fmt::UpperHex>::fmt
; Function Attrs: nounwind
declare dso_local noundef zeroext i1 @_RNvXsF_NtNtCsfdHVUBLYipf_4core3fmt3numxNtB7_8UpperHex3fmt(ptr noalias nofree noundef readonly align 8 captures(address, read_provenance) dereferenceable(8), ptr noalias nofree noundef align 4 dereferenceable(16)) unnamed_addr #1

; <i64 as core::fmt::LowerHex>::fmt
; Function Attrs: nounwind
declare dso_local noundef zeroext i1 @_RNvXsD_NtNtCsfdHVUBLYipf_4core3fmt3numxNtB7_8LowerHex3fmt(ptr noalias nofree noundef readonly align 8 captures(address, read_provenance) dereferenceable(8), ptr noalias nofree noundef align 4 dereferenceable(16)) unnamed_addr #1

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i16 @llvm.umax.i16(i16, i16) #21

; Function Attrs: mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i16 @llvm.umin.i16(i16, i16) #21

; <core::fmt::Formatter>::pad
; Function Attrs: nounwind
declare dso_local noundef zeroext i1 @_RNvMsa_NtCsfdHVUBLYipf_4core3fmtNtB5_9Formatter3pad(ptr noalias nofree noundef align 4 dereferenceable(16), ptr noalias nofree noundef nonnull readonly captures(address, read_provenance), i32 noundef) unnamed_addr #1

; Function Attrs: nocallback nofree nosync nounwind willreturn memory(inaccessiblemem: readwrite)
declare void @llvm.experimental.noalias.scope.decl(metadata) #27

; Function Attrs: nocallback nofree nosync nounwind speculatable willreturn memory(none)
declare i128 @llvm.abs.i128(i128, i1 immarg) #28

; Function Attrs: nocallback nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.abs.i32(i32, i1 immarg) #28

; Function Attrs: nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none)
declare i64 @llvm.smin.i64(i64, i64) #29

attributes #0 = { mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: write) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #1 = { nounwind "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #2 = { cold nounwind "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #3 = { nofree norecurse nosync nounwind memory(readwrite, target_mem: none) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #4 = { mustprogress nofree noinline norecurse nosync nounwind willreturn memory(none) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #5 = { nofree noinline norecurse nosync nounwind memory(none) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #6 = { noinline nounwind "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #7 = { mustprogress nofree noinline norecurse nosync nounwind willreturn memory(argmem: write) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #8 = { nofree norecurse nosync nounwind memory(argmem: write) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #9 = { mustprogress nofree norecurse nosync nounwind willreturn memory(none) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #10 = { mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: read) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #11 = { nofree norecurse nosync nounwind memory(argmem: read, inaccessiblemem: read) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #12 = { nofree norecurse nosync nounwind memory(argmem: read) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #13 = { nofree nosync nounwind memory(argmem: write) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #14 = { nofree norecurse nosync nounwind memory(argmem: readwrite, inaccessiblemem: readwrite) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #15 = { mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: readwrite) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #16 = { nofree norecurse nosync nounwind memory(argmem: readwrite) "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #17 = { inlinehint nounwind "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #18 = { mustprogress nocallback nofree nosync nounwind willreturn memory(argmem: readwrite) }
attributes #19 = { mustprogress nocallback nofree nosync nounwind willreturn memory(inaccessiblemem: write) }
attributes #20 = { cold noinline noreturn nounwind "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #21 = { mustprogress nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none) }
attributes #22 = { cold minsize noreturn nounwind optsize "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #23 = { cold minsize noinline noreturn nounwind optsize "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #24 = { nounwind allockind("realloc,aligned") allocsize(3) "alloc-family"="__rust_alloc" "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #25 = { nounwind allockind("alloc,uninitialized,aligned") allocsize(0) "alloc-family"="__rust_alloc" "alloc-variant-zeroed"="_RNvCs5WqGp7zLRnA_7___rustc19___rust_alloc_zeroed" "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #26 = { nounwind allockind("alloc,zeroed,aligned") allocsize(0) "alloc-family"="__rust_alloc" "target-cpu"="generic-rv32" "target-features"="+m,+zmmul,+forced-atomics" }
attributes #27 = { nocallback nofree nosync nounwind willreturn memory(inaccessiblemem: readwrite) }
attributes #28 = { nocallback nofree nosync nounwind speculatable willreturn memory(none) }
attributes #29 = { nocallback nocreateundeforpoison nofree nosync nounwind speculatable willreturn memory(none) }
attributes #30 = { nounwind }
attributes #31 = { noreturn nounwind }

!llvm.ident = !{!34}
!llvm.module.flags = !{!35}

!0 = !{i64 -7171711836878624272}
!1 = !{i64 604875842508935971}
!2 = !{i64 -561383023831439741}
!3 = !{i64 -5345310085187768496}
!4 = !{i64 8144194079689339372}
!5 = !{i64 1905596327430170617}
!6 = !{i64 1130407887601707625}
!7 = !{i64 -476551940882220796}
!8 = !{i64 -7356785847830825084}
!9 = !{i64 1797341770406418614}
!10 = !{i64 1748945170223832962}
!11 = !{i64 3067374041242249009}
!12 = !{i64 4707522950259638511}
!13 = !{i64 2398073883035078581}
!14 = !{i64 -3714485929071123437}
!15 = !{i64 -3980909882122170465}
!16 = !{i64 -4111671691497935377}
!17 = !{i64 3977534467143318904}
!18 = !{i64 -4271915864363898894}
!19 = !{i64 -7739548691658917515}
!20 = !{i64 -8010274970369591944}
!21 = !{i64 -3553474144576246366}
!22 = !{i64 344293564835534615}
!23 = !{i64 -6986586429049034725}
!24 = !{i64 -1144895219617868885}
!25 = !{i64 -2376958388675842368}
!26 = !{i64 3925005928820734199}
!27 = !{i64 -6618519521100262948}
!28 = !{i64 8220988597577644932}
!29 = !{i64 8991977269588539303}
!30 = !{i64 -5936078278338506823}
!31 = !{i64 9196232848904170383}
!32 = !{i64 6988179004836967522}
!33 = !{i64 -2961701429959378955}
!34 = !{!"rustc version 1.100.0 (0ef1bc386 2026-11-09)"}
!35 = !{i32 1, !"target-abi", !"ilp32"}
!36 = !{i64 -7506925232681801309}
!37 = !{i64 1301473943379344}
!38 = !{!39, !41}
!39 = distinct !{!39, !40, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterfENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %self"}
!40 = distinct !{!40, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterfENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels"}
!41 = distinct !{!41, !42, !"_RNvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB5_3MapINtNtNtBb_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1t_7Requant11per_channel0ENtNtNtB9_6traits8iterator8Iterator9size_hintB1v_: %self"}
!42 = distinct !{!42, !"_RNvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB5_3MapINtNtNtBb_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1t_7Requant11per_channel0ENtNtNtB9_6traits8iterator8Iterator9size_hintB1v_"}
!43 = !{!44, !45}
!44 = distinct !{!44, !40, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterfENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %_0"}
!45 = distinct !{!45, !42, !"_RNvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB5_3MapINtNtNtBb_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1t_7Requant11per_channel0ENtNtNtB9_6traits8iterator8Iterator9size_hintB1v_: %_0"}
!46 = !{}
!47 = !{!48}
!48 = distinct !{!48, !49, !"_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE7reserveBI_: %self"}
!49 = distinct !{!49, !"_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE7reserveBI_"}
!50 = !{i32 0, i32 -2147483648}
!51 = !{!"branch_weights", !"expected", i32 1, i32 2000}
!52 = !{!53}
!53 = distinct !{!53, !54, !"_RNCINvNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map8map_foldRfNtNtCs9CuNn8IFgV9_7kernels5quant7RequantuNCNvMBY_BW_11per_channel0NCINvNvNtNtNtB8_6traits8iterator8Iterator8for_each4callBW_NCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB35_3VecBW_E14extend_trustedINtB4_3MapINtNtNtBa_5slice4iter4IterfEB1B_EE0E0E0B10_: %elt"}
!54 = distinct !{!54, !"_RNCINvNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map8map_foldRfNtNtCs9CuNn8IFgV9_7kernels5quant7RequantuNCNvMBY_BW_11per_channel0NCINvNvNtNtNtB8_6traits8iterator8Iterator8for_each4callBW_NCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB35_3VecBW_E14extend_trustedINtB4_3MapINtNtNtBa_5slice4iter4IterfEB1B_EE0E0E0B10_"}
!55 = !{!56}
!56 = distinct !{!56, !57, !"_RNCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB4_7Requant11per_channel0B6_: %_2"}
!57 = distinct !{!57, !"_RNCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB4_7Requant11per_channel0B6_"}
!58 = !{!56, !53}
!59 = !{!60, !61, !62, !64, !66, !67, !69}
!60 = distinct !{!60, !57, !"_RNCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB4_7Requant11per_channel0B6_: %_1"}
!61 = distinct !{!61, !54, !"_RNCINvNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map8map_foldRfNtNtCs9CuNn8IFgV9_7kernels5quant7RequantuNCNvMBY_BW_11per_channel0NCINvNvNtNtNtB8_6traits8iterator8Iterator8for_each4callBW_NCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB35_3VecBW_E14extend_trustedINtB4_3MapINtNtNtBa_5slice4iter4IterfEB1B_EE0E0E0B10_: %_1"}
!62 = distinct !{!62, !63, !"_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterfENtNtNtNtBb_4iter6traits8iterator8Iterator4folduNCINvNtNtBY_8adapters3map8map_foldRfNtNtCs9CuNn8IFgV9_7kernels5quant7RequantuNCNvMB2f_B2d_11per_channel0NCINvNvBS_8for_each4callB2d_NCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3U_3VecB2d_E14extend_trustedINtB1I_3MapBF_B2S_EE0E0E0EB2h_: %f"}
!63 = distinct !{!63, !"_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterfENtNtNtNtBb_4iter6traits8iterator8Iterator4folduNCINvNtNtBY_8adapters3map8map_foldRfNtNtCs9CuNn8IFgV9_7kernels5quant7RequantuNCNvMB2f_B2d_11per_channel0NCINvNvBS_8for_each4callB2d_NCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3U_3VecB2d_E14extend_trustedINtB1I_3MapBF_B2S_EE0E0E0EB2h_"}
!64 = distinct !{!64, !65, !"_RINvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB6_3MapINtNtNtBc_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1u_7Requant11per_channel0ENtNtNtBa_6traits8iterator8Iterator4folduNCINvNvB2r_8for_each4callB1Y_NCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3H_3VecB1Y_E14extend_trustedBN_E0E0EB1w_: %self"}
!65 = distinct !{!65, !"_RINvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB6_3MapINtNtNtBc_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1u_7Requant11per_channel0ENtNtNtBa_6traits8iterator8Iterator4folduNCINvNvB2r_8for_each4callB1Y_NCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3H_3VecB1Y_E14extend_trustedBN_E0E0EB1w_"}
!66 = distinct !{!66, !65, !"_RINvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB6_3MapINtNtNtBc_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1u_7Requant11per_channel0ENtNtNtBa_6traits8iterator8Iterator4folduNCINvNvB2r_8for_each4callB1Y_NCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3H_3VecB1Y_E14extend_trustedBN_E0E0EB1w_: %g"}
!67 = distinct !{!67, !68, !"_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtBc_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1o_7Requant11per_channel0ENtNtNtBa_6traits8iterator8Iterator8for_eachNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3b_3VecB1S_E14extend_trustedB3_E0EB1q_: %self"}
!68 = distinct !{!68, !"_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtBc_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1o_7Requant11per_channel0ENtNtNtBa_6traits8iterator8Iterator8for_eachNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3b_3VecB1S_E14extend_trustedB3_E0EB1q_"}
!69 = distinct !{!69, !68, !"_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtBc_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1o_7Requant11per_channel0ENtNtNtBa_6traits8iterator8Iterator8for_eachNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3b_3VecB1S_E14extend_trustedB3_E0EB1q_: %f"}
!70 = !{!60, !56, !61, !53, !62, !64, !66, !67, !69}
!71 = !{!72, !74, !61, !53, !62, !64, !66, !67, !69}
!72 = distinct !{!72, !73, !"_RNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB8_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB1M_5slice4iter4IterfENCNvMBK_BI_11per_channel0EE0BM_: %_1"}
!73 = distinct !{!73, !"_RNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB8_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB1M_5slice4iter4IterfENCNvMBK_BI_11per_channel0EE0BM_"}
!74 = distinct !{!74, !75, !"_RNCINvNvNtNtNtNtCsfdHVUBLYipf_4core4iter6traits8iterator8Iterator8for_each4callNtNtCs9CuNn8IFgV9_7kernels5quant7RequantNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB22_3VecB1f_E14extend_trustedINtNtNtBc_8adapters3map3MapINtNtNtBe_5slice4iter4IterfENCNvMB1h_B1f_11per_channel0EE0E0B1j_: %_1"}
!75 = distinct !{!75, !"_RNCINvNvNtNtNtNtCsfdHVUBLYipf_4core4iter6traits8iterator8Iterator8for_each4callNtNtCs9CuNn8IFgV9_7kernels5quant7RequantNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB22_3VecB1f_E14extend_trustedINtNtNtBc_8adapters3map3MapINtNtNtBe_5slice4iter4IterfENCNvMB1h_B1f_11per_channel0EE0E0B1j_"}
!76 = !{!62, !64, !66, !67, !69}
!77 = !{i64 -5531837905980889779}
!78 = !{!79, !81, !83, !85, !87}
!79 = distinct !{!79, !80, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterhENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %self"}
!80 = distinct !{!80, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterhENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels"}
!81 = distinct !{!81, !82, !"_RNvYINtNtNtCsfdHVUBLYipf_4core5slice4iter4IterhENtNtNtNtB9_4iter8adapters3zip27TrustedRandomAccessNoCoerce4sizeCs9CuNn8IFgV9_7kernels: %self"}
!82 = distinct !{!82, !"_RNvYINtNtNtCsfdHVUBLYipf_4core5slice4iter4IterhENtNtNtNtB9_4iter8adapters3zip27TrustedRandomAccessNoCoerce4sizeCs9CuNn8IFgV9_7kernels"}
!83 = distinct !{!83, !84, !"_RNvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EEINtB5_7ZipImplBW_B1o_E9size_hintCs9CuNn8IFgV9_7kernels: %self"}
!84 = distinct !{!84, !"_RNvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EEINtB5_7ZipImplBW_B1o_E9size_hintCs9CuNn8IFgV9_7kernels"}
!85 = distinct !{!85, !86, !"_RNvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB4_3ZipINtNtNtBa_5slice4iter4IterhEINtNtNtBa_5array4iter8IntoIterhKj40_EENtNtNtB8_6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %self"}
!86 = distinct !{!86, !"_RNvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB4_3ZipINtNtNtBa_5slice4iter4IterhEINtNtNtBa_5array4iter8IntoIterhKj40_EENtNtNtB8_6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels"}
!87 = distinct !{!87, !88, !"_RNvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB5_3MapINtNtB7_3zip3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtB9_6traits8iterator8Iterator9size_hintB2m_: %self"}
!88 = distinct !{!88, !"_RNvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB5_3MapINtNtB7_3zip3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtB9_6traits8iterator8Iterator9size_hintB2m_"}
!89 = !{!90, !91, !92, !93}
!90 = distinct !{!90, !80, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterhENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %_0"}
!91 = distinct !{!91, !84, !"_RNvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EEINtB5_7ZipImplBW_B1o_E9size_hintCs9CuNn8IFgV9_7kernels: %_0"}
!92 = distinct !{!92, !86, !"_RNvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB4_3ZipINtNtNtBa_5slice4iter4IterhEINtNtNtBa_5array4iter8IntoIterhKj40_EENtNtNtB8_6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %_0"}
!93 = distinct !{!93, !88, !"_RNvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB5_3MapINtNtB7_3zip3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtB9_6traits8iterator8Iterator9size_hintB2m_: %_0"}
!94 = !{!95, !97, !83, !85, !87}
!95 = distinct !{!95, !96, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %self"}
!96 = distinct !{!96, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels"}
!97 = distinct !{!97, !98, !"_RNvYINtNtNtCsfdHVUBLYipf_4core5array4iter8IntoIterhKj40_ENtNtNtNtB9_4iter8adapters3zip27TrustedRandomAccessNoCoerce4sizeCs9CuNn8IFgV9_7kernels: %self"}
!98 = distinct !{!98, !"_RNvYINtNtNtCsfdHVUBLYipf_4core5array4iter8IntoIterhKj40_ENtNtNtNtB9_4iter8adapters3zip27TrustedRandomAccessNoCoerce4sizeCs9CuNn8IFgV9_7kernels"}
!99 = !{!100, !91, !92, !93}
!100 = distinct !{!100, !96, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %_0"}
!101 = !{!102}
!102 = distinct !{!102, !103, !"_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels: %self"}
!103 = distinct !{!103, !"_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels"}
!104 = !{!105}
!105 = distinct !{!105, !106, !"_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator8for_eachNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3M_3VechE14extend_trustedB3_E0EB2h_: %self"}
!106 = distinct !{!106, !"_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator8for_eachNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3M_3VechE14extend_trustedB3_E0EB2h_"}
!107 = !{!108}
!108 = distinct !{!108, !109, !"_RINvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB6_3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator4folduNCINvNvB32_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4f_3VechE14extend_trustedBN_E0E0EB2n_: %self"}
!109 = distinct !{!109, !"_RINvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB6_3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator4folduNCINvNvB32_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4f_3VechE14extend_trustedBN_E0E0EB2n_"}
!110 = !{!111}
!111 = distinct !{!111, !112, !"_RINvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENtNtNtB9_6traits8iterator8Iterator4folduNCINvNtB7_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvB20_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4r_3VechE14extend_trustedINtB2J_3MapBM_B38_EE0E0E0EB3e_: %self"}
!112 = distinct !{!112, !"_RINvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENtNtNtB9_6traits8iterator8Iterator4folduNCINvNtB7_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvB20_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4r_3VechE14extend_trustedINtB2J_3MapBM_B38_EE0E0E0EB3e_"}
!113 = !{!114}
!114 = distinct !{!114, !115, !"_RINvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB6_3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EEINtB6_7ZipImplBX_B1p_E4folduNCINvNtB8_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBa_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4K_3VechE14extend_trustedINtB2y_3MapBN_B2X_EE0E0E0EB33_: %self"}
!115 = distinct !{!115, !"_RINvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB6_3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EEINtB6_7ZipImplBX_B1p_E4folduNCINvNtB8_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBa_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4K_3VechE14extend_trustedINtB2y_3MapBN_B2X_EE0E0E0EB33_"}
!116 = !{!117, !119, !121, !114, !111, !108, !105}
!117 = distinct !{!117, !118, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterhENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %self"}
!118 = distinct !{!118, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterhENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels"}
!119 = distinct !{!119, !120, !"_RNvYINtNtNtCsfdHVUBLYipf_4core5slice4iter4IterhENtNtNtNtB9_4iter8adapters3zip27TrustedRandomAccessNoCoerce4sizeCs9CuNn8IFgV9_7kernels: %self"}
!120 = distinct !{!120, !"_RNvYINtNtNtCsfdHVUBLYipf_4core5slice4iter4IterhENtNtNtNtB9_4iter8adapters3zip27TrustedRandomAccessNoCoerce4sizeCs9CuNn8IFgV9_7kernels"}
!121 = distinct !{!121, !122, !"_RNvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EEINtB5_7ZipImplBW_B1o_E9size_hintCs9CuNn8IFgV9_7kernels: %self"}
!122 = distinct !{!122, !"_RNvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EEINtB5_7ZipImplBW_B1o_E9size_hintCs9CuNn8IFgV9_7kernels"}
!123 = !{!124, !125, !126, !127, !128, !129}
!124 = distinct !{!124, !118, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterhENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %_0"}
!125 = distinct !{!125, !122, !"_RNvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EEINtB5_7ZipImplBW_B1o_E9size_hintCs9CuNn8IFgV9_7kernels: %_0"}
!126 = distinct !{!126, !115, !"_RINvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB6_3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EEINtB6_7ZipImplBX_B1p_E4folduNCINvNtB8_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBa_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4K_3VechE14extend_trustedINtB2y_3MapBN_B2X_EE0E0E0EB33_: %f"}
!127 = distinct !{!127, !112, !"_RINvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENtNtNtB9_6traits8iterator8Iterator4folduNCINvNtB7_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvB20_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4r_3VechE14extend_trustedINtB2J_3MapBM_B38_EE0E0E0EB3e_: %f"}
!128 = distinct !{!128, !109, !"_RINvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB6_3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator4folduNCINvNvB32_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4f_3VechE14extend_trustedBN_E0E0EB2n_: %g"}
!129 = distinct !{!129, !106, !"_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator8for_eachNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3M_3VechE14extend_trustedB3_E0EB2h_: %f"}
!130 = !{!131, !133, !121, !114, !111, !108, !105}
!131 = distinct !{!131, !132, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %self"}
!132 = distinct !{!132, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels"}
!133 = distinct !{!133, !134, !"_RNvYINtNtNtCsfdHVUBLYipf_4core5array4iter8IntoIterhKj40_ENtNtNtNtB9_4iter8adapters3zip27TrustedRandomAccessNoCoerce4sizeCs9CuNn8IFgV9_7kernels: %self"}
!134 = distinct !{!134, !"_RNvYINtNtNtCsfdHVUBLYipf_4core5array4iter8IntoIterhKj40_ENtNtNtNtB9_4iter8adapters3zip27TrustedRandomAccessNoCoerce4sizeCs9CuNn8IFgV9_7kernels"}
!135 = !{!136, !125, !126, !127, !128, !129}
!136 = distinct !{!136, !132, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %_0"}
!137 = !{!114, !111, !108, !105}
!138 = !{!126, !127, !128, !129}
!139 = !{!140, !114, !111, !108, !105}
!140 = distinct !{!140, !141, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator24___iterator_get_uncheckedCs9CuNn8IFgV9_7kernels: %self"}
!141 = distinct !{!141, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator24___iterator_get_uncheckedCs9CuNn8IFgV9_7kernels"}
!142 = !{!143}
!143 = distinct !{!143, !144, !"_RNCINvNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtB8_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB2O_3VechE14extend_trustedINtB4_3MapINtNtB6_3zip3ZipINtNtNtBa_5slice4iter4IterhEINtNtNtBa_5array4iter8IntoIterhKj40_EEB11_EE0E0E0B17_: %elt.0"}
!144 = distinct !{!144, !"_RNCINvNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtB8_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB2O_3VechE14extend_trustedINtB4_3MapINtNtB6_3zip3ZipINtNtNtBa_5slice4iter4IterhEINtNtNtBa_5array4iter8IntoIterhKj40_EEB11_EE0E0E0B17_"}
!145 = !{!146, !148, !143}
!146 = distinct !{!146, !147, !"_RNvXs2o_NtNtCsfdHVUBLYipf_4core3ops3bitRhINtB6_6BitXorhE6bitxor: %self"}
!147 = distinct !{!147, !"_RNvXs2o_NtNtCsfdHVUBLYipf_4core3ops3bitRhINtB6_6BitXorhE6bitxor"}
!148 = distinct !{!148, !149, !"_RNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0B5_: %_2.0"}
!149 = distinct !{!149, !"_RNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0B5_"}
!150 = !{!151, !114, !126, !111, !127, !108, !128, !105, !129}
!151 = distinct !{!151, !144, !"_RNCINvNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtB8_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB2O_3VechE14extend_trustedINtB4_3MapINtNtB6_3zip3ZipINtNtNtBa_5slice4iter4IterhEINtNtNtBa_5array4iter8IntoIterhKj40_EEB11_EE0E0E0B17_: %_1"}
!152 = !{!153, !155, !151, !143, !114, !126, !111, !127, !108, !128, !105, !129}
!153 = distinct !{!153, !154, !"_RNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB8_3VechE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB15_3zip3ZipINtNtNtB19_5slice4iter4IterhEINtNtNtB19_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0B3h_: %_1"}
!154 = distinct !{!154, !"_RNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB8_3VechE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB15_3zip3ZipINtNtNtB19_5slice4iter4IterhEINtNtNtB19_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0B3h_"}
!155 = distinct !{!155, !156, !"_RNCINvNvNtNtNtNtCsfdHVUBLYipf_4core4iter6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB1p_3VechE14extend_trustedINtNtNtBc_8adapters3map3MapINtNtB2n_3zip3ZipINtNtNtBe_5slice4iter4IterhEINtNtNtBe_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0E0B4a_: %_1"}
!156 = distinct !{!156, !"_RNCINvNvNtNtNtNtCsfdHVUBLYipf_4core4iter6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB1p_3VechE14extend_trustedINtNtNtBc_8adapters3map3MapINtNtB2n_3zip3ZipINtNtNtBe_5slice4iter4IterhEINtNtNtBe_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0E0B4a_"}
!157 = !{!158, !160, !162, !164, !166, !114, !126, !111, !127, !108, !128, !105, !129}
!158 = distinct !{!158, !159, !"_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec15set_len_on_dropNtB4_12SetLenOnDropNtNtNtCsfdHVUBLYipf_4core3ops4drop4Drop4drop: %self"}
!159 = distinct !{!159, !"_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec15set_len_on_dropNtB4_12SetLenOnDropNtNtNtCsfdHVUBLYipf_4core3ops4drop4Drop4drop"}
!160 = distinct !{!160, !161, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNtNtNtCs2EW9f0pCjTn_5alloc3vec15set_len_on_drop12SetLenOnDropECs9CuNn8IFgV9_7kernels: %_1"}
!161 = distinct !{!161, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNtNtNtCs2EW9f0pCjTn_5alloc3vec15set_len_on_drop12SetLenOnDropECs9CuNn8IFgV9_7kernels"}
!162 = distinct !{!162, !163, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtBK_3VechE14extend_trustedINtNtNtNtB4_4iter8adapters3map3MapINtNtB1H_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0EB3B_: %_1"}
!163 = distinct !{!163, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtBK_3VechE14extend_trustedINtNtNtNtB4_4iter8adapters3map3MapINtNtB1H_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0EB3B_"}
!164 = distinct !{!164, !165, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvNvNtNtNtNtB4_4iter6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB1L_3VechE14extend_trustedINtNtNtBO_8adapters3map3MapINtNtB2J_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0E0EB4w_: %_1"}
!165 = distinct !{!165, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvNvNtNtNtNtB4_4iter6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB1L_3VechE14extend_trustedINtNtNtBO_8adapters3map3MapINtNtB2J_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0E0EB4w_"}
!166 = distinct !{!166, !167, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvNtNtNtB4_4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBK_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3a_3VechE14extend_trustedINtBG_3MapINtNtBI_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EEB1n_EE0E0E0EB1t_: %_1"}
!167 = distinct !{!167, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvNtNtNtB4_4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBK_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3a_3VechE14extend_trustedINtBG_3MapINtNtBI_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EEB1n_EE0E0E0EB1t_"}
!168 = !{i64 6278102570899327263}
!169 = !{!"branch_weights", !"expected", i32 2000, i32 1}
!170 = !{i64 -1076138079934429294}
!171 = !{i64 -9012368192942038859}
!172 = !{!173}
!173 = distinct !{!173, !174, !"_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner14grow_amortizedCs9CuNn8IFgV9_7kernels: %self"}
!174 = distinct !{!174, !"_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner14grow_amortizedCs9CuNn8IFgV9_7kernels"}
!175 = !{i32 0, i32 2}
!176 = !{i32 0, i32 -2147483647}
!177 = !{i64 -6116966351875606347}
!178 = !{!179}
!179 = distinct !{!179, !180, !"_RINvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENtNtNtB9_6traits8iterator8Iterator4folduNCINvNtB7_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvB20_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4r_3VechE14extend_trustedINtB2J_3MapBM_B38_EE0E0E0EB3e_: %self"}
!180 = distinct !{!180, !"_RINvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENtNtNtB9_6traits8iterator8Iterator4folduNCINvNtB7_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvB20_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4r_3VechE14extend_trustedINtB2J_3MapBM_B38_EE0E0E0EB3e_"}
!181 = !{!182}
!182 = distinct !{!182, !183, !"_RINvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB6_3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EEINtB6_7ZipImplBX_B1p_E4folduNCINvNtB8_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBa_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4K_3VechE14extend_trustedINtB2y_3MapBN_B2X_EE0E0E0EB33_: %self"}
!183 = distinct !{!183, !"_RINvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB6_3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EEINtB6_7ZipImplBX_B1p_E4folduNCINvNtB8_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBa_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4K_3VechE14extend_trustedINtB2y_3MapBN_B2X_EE0E0E0EB33_"}
!184 = !{!185, !187, !189, !182, !179}
!185 = distinct !{!185, !186, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterhENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %self"}
!186 = distinct !{!186, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterhENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels"}
!187 = distinct !{!187, !188, !"_RNvYINtNtNtCsfdHVUBLYipf_4core5slice4iter4IterhENtNtNtNtB9_4iter8adapters3zip27TrustedRandomAccessNoCoerce4sizeCs9CuNn8IFgV9_7kernels: %self"}
!188 = distinct !{!188, !"_RNvYINtNtNtCsfdHVUBLYipf_4core5slice4iter4IterhENtNtNtNtB9_4iter8adapters3zip27TrustedRandomAccessNoCoerce4sizeCs9CuNn8IFgV9_7kernels"}
!189 = distinct !{!189, !190, !"_RNvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EEINtB5_7ZipImplBW_B1o_E9size_hintCs9CuNn8IFgV9_7kernels: %self"}
!190 = distinct !{!190, !"_RNvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EEINtB5_7ZipImplBW_B1o_E9size_hintCs9CuNn8IFgV9_7kernels"}
!191 = !{!192, !193, !194, !195}
!192 = distinct !{!192, !186, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterhENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %_0"}
!193 = distinct !{!193, !190, !"_RNvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EEINtB5_7ZipImplBW_B1o_E9size_hintCs9CuNn8IFgV9_7kernels: %_0"}
!194 = distinct !{!194, !183, !"_RINvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB6_3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EEINtB6_7ZipImplBX_B1p_E4folduNCINvNtB8_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBa_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4K_3VechE14extend_trustedINtB2y_3MapBN_B2X_EE0E0E0EB33_: %f"}
!195 = distinct !{!195, !180, !"_RINvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENtNtNtB9_6traits8iterator8Iterator4folduNCINvNtB7_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvB20_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4r_3VechE14extend_trustedINtB2J_3MapBM_B38_EE0E0E0EB3e_: %f"}
!196 = !{!197, !199, !189, !182, !179}
!197 = distinct !{!197, !198, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %self"}
!198 = distinct !{!198, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels"}
!199 = distinct !{!199, !200, !"_RNvYINtNtNtCsfdHVUBLYipf_4core5array4iter8IntoIterhKj40_ENtNtNtNtB9_4iter8adapters3zip27TrustedRandomAccessNoCoerce4sizeCs9CuNn8IFgV9_7kernels: %self"}
!200 = distinct !{!200, !"_RNvYINtNtNtCsfdHVUBLYipf_4core5array4iter8IntoIterhKj40_ENtNtNtNtB9_4iter8adapters3zip27TrustedRandomAccessNoCoerce4sizeCs9CuNn8IFgV9_7kernels"}
!201 = !{!202, !193, !194, !195}
!202 = distinct !{!202, !198, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %_0"}
!203 = !{!182, !179}
!204 = !{!194, !195}
!205 = !{!206, !182, !179}
!206 = distinct !{!206, !207, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator24___iterator_get_uncheckedCs9CuNn8IFgV9_7kernels: %self"}
!207 = distinct !{!207, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator24___iterator_get_uncheckedCs9CuNn8IFgV9_7kernels"}
!208 = !{!209}
!209 = distinct !{!209, !210, !"_RNCINvNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtB8_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB2O_3VechE14extend_trustedINtB4_3MapINtNtB6_3zip3ZipINtNtNtBa_5slice4iter4IterhEINtNtNtBa_5array4iter8IntoIterhKj40_EEB11_EE0E0E0B17_: %elt.0"}
!210 = distinct !{!210, !"_RNCINvNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtB8_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB2O_3VechE14extend_trustedINtB4_3MapINtNtB6_3zip3ZipINtNtNtBa_5slice4iter4IterhEINtNtNtBa_5array4iter8IntoIterhKj40_EEB11_EE0E0E0B17_"}
!211 = !{!212, !214, !209}
!212 = distinct !{!212, !213, !"_RNvXs2o_NtNtCsfdHVUBLYipf_4core3ops3bitRhINtB6_6BitXorhE6bitxor: %self"}
!213 = distinct !{!213, !"_RNvXs2o_NtNtCsfdHVUBLYipf_4core3ops3bitRhINtB6_6BitXorhE6bitxor"}
!214 = distinct !{!214, !215, !"_RNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0B5_: %_2.0"}
!215 = distinct !{!215, !"_RNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0B5_"}
!216 = !{!217, !182, !194, !179, !195}
!217 = distinct !{!217, !210, !"_RNCINvNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtB8_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB2O_3VechE14extend_trustedINtB4_3MapINtNtB6_3zip3ZipINtNtNtBa_5slice4iter4IterhEINtNtNtBa_5array4iter8IntoIterhKj40_EEB11_EE0E0E0B17_: %_1"}
!218 = !{!219, !221, !217, !209, !182, !194, !179, !195}
!219 = distinct !{!219, !220, !"_RNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB8_3VechE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB15_3zip3ZipINtNtNtB19_5slice4iter4IterhEINtNtNtB19_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0B3h_: %_1"}
!220 = distinct !{!220, !"_RNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB8_3VechE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB15_3zip3ZipINtNtNtB19_5slice4iter4IterhEINtNtNtB19_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0B3h_"}
!221 = distinct !{!221, !222, !"_RNCINvNvNtNtNtNtCsfdHVUBLYipf_4core4iter6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB1p_3VechE14extend_trustedINtNtNtBc_8adapters3map3MapINtNtB2n_3zip3ZipINtNtNtBe_5slice4iter4IterhEINtNtNtBe_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0E0B4a_: %_1"}
!222 = distinct !{!222, !"_RNCINvNvNtNtNtNtCsfdHVUBLYipf_4core4iter6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB1p_3VechE14extend_trustedINtNtNtBc_8adapters3map3MapINtNtB2n_3zip3ZipINtNtNtBe_5slice4iter4IterhEINtNtNtBe_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0E0B4a_"}
!223 = !{!224, !226, !228, !230, !232, !182, !194, !179, !195}
!224 = distinct !{!224, !225, !"_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec15set_len_on_dropNtB4_12SetLenOnDropNtNtNtCsfdHVUBLYipf_4core3ops4drop4Drop4drop: %self"}
!225 = distinct !{!225, !"_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec15set_len_on_dropNtB4_12SetLenOnDropNtNtNtCsfdHVUBLYipf_4core3ops4drop4Drop4drop"}
!226 = distinct !{!226, !227, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNtNtNtCs2EW9f0pCjTn_5alloc3vec15set_len_on_drop12SetLenOnDropECs9CuNn8IFgV9_7kernels: %_1"}
!227 = distinct !{!227, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNtNtNtCs2EW9f0pCjTn_5alloc3vec15set_len_on_drop12SetLenOnDropECs9CuNn8IFgV9_7kernels"}
!228 = distinct !{!228, !229, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtBK_3VechE14extend_trustedINtNtNtNtB4_4iter8adapters3map3MapINtNtB1H_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0EB3B_: %_1"}
!229 = distinct !{!229, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtBK_3VechE14extend_trustedINtNtNtNtB4_4iter8adapters3map3MapINtNtB1H_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0EB3B_"}
!230 = distinct !{!230, !231, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvNvNtNtNtNtB4_4iter6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB1L_3VechE14extend_trustedINtNtNtBO_8adapters3map3MapINtNtB2J_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0E0EB4w_: %_1"}
!231 = distinct !{!231, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvNvNtNtNtNtB4_4iter6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB1L_3VechE14extend_trustedINtNtNtBO_8adapters3map3MapINtNtB2J_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0E0EB4w_"}
!232 = distinct !{!232, !233, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvNtNtNtB4_4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBK_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3a_3VechE14extend_trustedINtBG_3MapINtNtBI_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EEB1n_EE0E0E0EB1t_: %_1"}
!233 = distinct !{!233, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvNtNtNtB4_4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBK_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3a_3VechE14extend_trustedINtBG_3MapINtNtBI_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EEB1n_EE0E0E0EB1t_"}
!234 = !{i64 -823750553424450846}
!235 = !{i64 8}
!236 = !{!237}
!237 = distinct !{!237, !238, !"_RNCINvNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map8map_foldRfNtNtCs9CuNn8IFgV9_7kernels5quant7RequantuNCNvMBY_BW_11per_channel0NCINvNvNtNtNtB8_6traits8iterator8Iterator8for_each4callBW_NCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB35_3VecBW_E14extend_trustedINtB4_3MapINtNtNtBa_5slice4iter4IterfEB1B_EE0E0E0B10_: %elt"}
!238 = distinct !{!238, !"_RNCINvNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map8map_foldRfNtNtCs9CuNn8IFgV9_7kernels5quant7RequantuNCNvMBY_BW_11per_channel0NCINvNvNtNtNtB8_6traits8iterator8Iterator8for_each4callBW_NCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB35_3VecBW_E14extend_trustedINtB4_3MapINtNtNtBa_5slice4iter4IterfEB1B_EE0E0E0B10_"}
!239 = !{!240}
!240 = distinct !{!240, !241, !"_RNCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB4_7Requant11per_channel0B6_: %_2"}
!241 = distinct !{!241, !"_RNCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB4_7Requant11per_channel0B6_"}
!242 = !{!240, !237}
!243 = !{!244, !245, !246}
!244 = distinct !{!244, !241, !"_RNCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB4_7Requant11per_channel0B6_: %_1"}
!245 = distinct !{!245, !238, !"_RNCINvNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map8map_foldRfNtNtCs9CuNn8IFgV9_7kernels5quant7RequantuNCNvMBY_BW_11per_channel0NCINvNvNtNtNtB8_6traits8iterator8Iterator8for_each4callBW_NCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB35_3VecBW_E14extend_trustedINtB4_3MapINtNtNtBa_5slice4iter4IterfEB1B_EE0E0E0B10_: %_1"}
!246 = distinct !{!246, !247, !"_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterfENtNtNtNtBb_4iter6traits8iterator8Iterator4folduNCINvNtNtBY_8adapters3map8map_foldRfNtNtCs9CuNn8IFgV9_7kernels5quant7RequantuNCNvMB2f_B2d_11per_channel0NCINvNvBS_8for_each4callB2d_NCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3U_3VecB2d_E14extend_trustedINtB1I_3MapBF_B2S_EE0E0E0EB2h_: %f"}
!247 = distinct !{!247, !"_RINvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB7_4IterfENtNtNtNtBb_4iter6traits8iterator8Iterator4folduNCINvNtNtBY_8adapters3map8map_foldRfNtNtCs9CuNn8IFgV9_7kernels5quant7RequantuNCNvMB2f_B2d_11per_channel0NCINvNvBS_8for_each4callB2d_NCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3U_3VecB2d_E14extend_trustedINtB1I_3MapBF_B2S_EE0E0E0EB2h_"}
!248 = !{!244, !240, !245, !237, !246}
!249 = !{!250, !252, !245, !237, !246}
!250 = distinct !{!250, !251, !"_RNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB8_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB1M_5slice4iter4IterfENCNvMBK_BI_11per_channel0EE0BM_: %_1"}
!251 = distinct !{!251, !"_RNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB8_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB1M_5slice4iter4IterfENCNvMBK_BI_11per_channel0EE0BM_"}
!252 = distinct !{!252, !253, !"_RNCINvNvNtNtNtNtCsfdHVUBLYipf_4core4iter6traits8iterator8Iterator8for_each4callNtNtCs9CuNn8IFgV9_7kernels5quant7RequantNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB22_3VecB1f_E14extend_trustedINtNtNtBc_8adapters3map3MapINtNtNtBe_5slice4iter4IterfENCNvMB1h_B1f_11per_channel0EE0E0B1j_: %_1"}
!253 = distinct !{!253, !"_RNCINvNvNtNtNtNtCsfdHVUBLYipf_4core4iter6traits8iterator8Iterator8for_each4callNtNtCs9CuNn8IFgV9_7kernels5quant7RequantNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB22_3VecB1f_E14extend_trustedINtNtNtBc_8adapters3map3MapINtNtNtBe_5slice4iter4IterfENCNvMB1h_B1f_11per_channel0EE0E0B1j_"}
!254 = !{!246}
!255 = !{i64 30373279770695734}
!256 = !{i64 71983728491585559}
!257 = !{i64 -6250981934289761246}
!258 = !{i64 -5682737271136927562}
!259 = !{i64 -4565040291619014946}
!260 = !{i64 -8806326200389745992}
!261 = !{i64 -6931931081111976285}
!262 = !{i64 5748181272124259106}
!263 = !{i64 -1178035981227996918}
!264 = !{i64 -5090230433724039104}
!265 = !{i64 -6935057835460520196}
!266 = !{i64 8280375728263751800}
!267 = !{i64 6829511501435662787}
!268 = !{i64 4655695194968469742}
!269 = !{i64 5984238779399206033}
!270 = !{i64 6181275357508010021}
!271 = !{i64 3338433861371147293}
!272 = !{i64 5861234257415196584}
!273 = !{i64 135897440439423374}
!274 = !{i64 -6101102305506798665}
!275 = !{i64 -39368591521085087}
!276 = !{!277}
!277 = distinct !{!277, !278, !"_RNvNtCs9CuNn8IFgV9_7kernels8chacha2013quarter_round: %_0"}
!278 = distinct !{!278, !"_RNvNtCs9CuNn8IFgV9_7kernels8chacha2013quarter_round"}
!279 = !{i64 -7075625354989519083}
!280 = !{i64 -5895403104124477593}
!281 = !{i64 1481988007327521715}
!282 = !{i64 1549292439500935198}
!283 = !{i64 -6710944792386918913}
!284 = !{i64 -2291025395485479304}
!285 = !{i64 1321889198672158486}
!286 = !{i64 4322572296437163234}
!287 = !{!288}
!288 = distinct !{!288, !289, !"_RINvYINtNtNtCsfdHVUBLYipf_4core5slice4iter4IterfENtNtNtNtBa_4iter6traits8iterator8Iterator3mapNtNtCs9CuNn8IFgV9_7kernels5quant7RequantNCNvMB1w_B1u_11per_channel0EB1y_: %_0"}
!289 = distinct !{!289, !"_RINvYINtNtNtCsfdHVUBLYipf_4core5slice4iter4IterfENtNtNtNtBa_4iter6traits8iterator8Iterator3mapNtNtCs9CuNn8IFgV9_7kernels5quant7RequantNCNvMB1w_B1u_11per_channel0EB1y_"}
!290 = !{!291, !292}
!291 = distinct !{!291, !289, !"_RINvYINtNtNtCsfdHVUBLYipf_4core5slice4iter4IterfENtNtNtNtBa_4iter6traits8iterator8Iterator3mapNtNtCs9CuNn8IFgV9_7kernels5quant7RequantNCNvMB1w_B1u_11per_channel0EB1y_: %f.0"}
!292 = distinct !{!292, !289, !"_RINvYINtNtNtCsfdHVUBLYipf_4core5slice4iter4IterfENtNtNtNtBa_4iter6traits8iterator8Iterator3mapNtNtCs9CuNn8IFgV9_7kernels5quant7RequantNCNvMB1w_B1u_11per_channel0EB1y_: %f.1"}
!293 = !{!294, !296, !297, !299, !300, !302, !303, !305}
!294 = distinct !{!294, !295, !"_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec21spec_from_iter_nestedINtB6_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantEINtB4_18SpecFromIterNestedB13_INtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB2l_5slice4iter4IterfENCNvMB15_B13_11per_channel0EE9from_iterB17_: %_0"}
!295 = distinct !{!295, !"_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec21spec_from_iter_nestedINtB6_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantEINtB4_18SpecFromIterNestedB13_INtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB2l_5slice4iter4IterfENCNvMB15_B13_11per_channel0EE9from_iterB17_"}
!296 = distinct !{!296, !295, !"_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec21spec_from_iter_nestedINtB6_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantEINtB4_18SpecFromIterNestedB13_INtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB2l_5slice4iter4IterfENCNvMB15_B13_11per_channel0EE9from_iterB17_: %iterator"}
!297 = distinct !{!297, !298, !"_RNvXNtNtCs2EW9f0pCjTn_5alloc3vec14spec_from_iterINtB4_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantEINtB2_12SpecFromIterBU_INtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB25_5slice4iter4IterfENCNvMBW_BU_11per_channel0EE9from_iterBY_: %_0"}
!298 = distinct !{!298, !"_RNvXNtNtCs2EW9f0pCjTn_5alloc3vec14spec_from_iterINtB4_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantEINtB2_12SpecFromIterBU_INtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB25_5slice4iter4IterfENCNvMBW_BU_11per_channel0EE9from_iterBY_"}
!299 = distinct !{!299, !298, !"_RNvXNtNtCs2EW9f0pCjTn_5alloc3vec14spec_from_iterINtB4_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantEINtB2_12SpecFromIterBU_INtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB25_5slice4iter4IterfENCNvMBW_BU_11per_channel0EE9from_iterBY_: %iterator"}
!300 = distinct !{!300, !301, !"_RINvXsf_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantEINtNtNtNtCsfdHVUBLYipf_4core4iter6traits7collect12FromIteratorBG_E9from_iterINtNtNtB1s_8adapters3map3MapINtNtNtB1u_5slice4iter4IterfENCNvMBI_BG_11per_channel0EEBK_: %_0"}
!301 = distinct !{!301, !"_RINvXsf_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantEINtNtNtNtCsfdHVUBLYipf_4core4iter6traits7collect12FromIteratorBG_E9from_iterINtNtNtB1s_8adapters3map3MapINtNtNtB1u_5slice4iter4IterfENCNvMBI_BG_11per_channel0EEBK_"}
!302 = distinct !{!302, !301, !"_RINvXsf_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantEINtNtNtNtCsfdHVUBLYipf_4core4iter6traits7collect12FromIteratorBG_E9from_iterINtNtNtB1s_8adapters3map3MapINtNtNtB1u_5slice4iter4IterfENCNvMBI_BG_11per_channel0EEBK_: %iter"}
!303 = distinct !{!303, !304, !"_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtBc_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1o_7Requant11per_channel0ENtNtNtBa_6traits8iterator8Iterator7collectINtNtCs2EW9f0pCjTn_5alloc3vec3VecB1S_EEB1q_: %_0"}
!304 = distinct !{!304, !"_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtBc_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1o_7Requant11per_channel0ENtNtNtBa_6traits8iterator8Iterator7collectINtNtCs2EW9f0pCjTn_5alloc3vec3VecB1S_EEB1q_"}
!305 = distinct !{!305, !304, !"_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtBc_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1o_7Requant11per_channel0ENtNtNtBa_6traits8iterator8Iterator7collectINtNtCs2EW9f0pCjTn_5alloc3vec3VecB1S_EEB1q_: %self"}
!306 = !{!"branch_weights", i32 2002, i32 2000}
!307 = !{!308, !294, !296, !297, !299, !300, !302, !303, !305}
!308 = distinct !{!308, !309, !"_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels: %_0"}
!309 = distinct !{!309, !"_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels"}
!310 = !{!294, !297, !300, !303}
!311 = !{!296, !299, !302, !305}
!312 = !{i64 3735138728526680943}
!313 = !{i64 768251821746690203}
!314 = !{!315}
!315 = distinct !{!315, !316, !"_RNvMs5_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner14current_memoryCs9CuNn8IFgV9_7kernels: %self"}
!316 = distinct !{!316, !"_RNvMs5_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner14current_memoryCs9CuNn8IFgV9_7kernels"}
!317 = !{!318}
!318 = distinct !{!318, !316, !"_RNvMs5_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner14current_memoryCs9CuNn8IFgV9_7kernels: %_0"}
!319 = !{i64 -3498988554199626101}
!320 = !{i64 3657209296811065168}
!321 = !{i64 -1923836227063655044}
!322 = !{i64 -350238929669843827}
!323 = !{i64 -6413192739378069003}
!324 = !{i64 8170083333918967066}
!325 = !{i64 -4842914264937604901}
!326 = !{!327}
!327 = distinct !{!327, !328, !"_RINvMNtCsfdHVUBLYipf_4core6optionINtB3_6OptionlE5ok_orNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorEBU_: %_0"}
!328 = distinct !{!328, !"_RINvMNtCsfdHVUBLYipf_4core6optionINtB3_6OptionlE5ok_orNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorEBU_"}
!329 = !{i64 5867300708101806075}
!330 = !{!331}
!331 = distinct !{!331, !332, !"_RNvXsq_NtCsfdHVUBLYipf_4core6resultINtB5_6ResultlNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorEINtNtNtB7_3ops9try_trait12FromResidualIBy_zBL_EE13from_residualBP_: %_0"}
!332 = distinct !{!332, !"_RNvXsq_NtCsfdHVUBLYipf_4core6resultINtB5_6ResultlNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorEINtNtNtB7_3ops9try_trait12FromResidualIBy_zBL_EE13from_residualBP_"}
!333 = !{!334, !336}
!334 = distinct !{!334, !335, !"_RINvMNtCsfdHVUBLYipf_4core6resultINtB3_6ResultlNtNtNtB5_3num5error15TryFromIntErrorE7map_errNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorNCNvB1u_6narrow0EB1w_: %_0"}
!335 = distinct !{!335, !"_RINvMNtCsfdHVUBLYipf_4core6resultINtB3_6ResultlNtNtNtB5_3num5error15TryFromIntErrorE7map_errNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorNCNvB1u_6narrow0EB1w_"}
!336 = distinct !{!336, !337, !"_RNvNtCs9CuNn8IFgV9_7kernels3q166narrow: %_0"}
!337 = distinct !{!337, !"_RNvNtCs9CuNn8IFgV9_7kernels3q166narrow"}
!338 = !{!339}
!339 = distinct !{!339, !335, !"_RINvMNtCsfdHVUBLYipf_4core6resultINtB3_6ResultlNtNtNtB5_3num5error15TryFromIntErrorE7map_errNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorNCNvB1u_6narrow0EB1w_: %self"}
!340 = !{i64 -7695297678160970651}
!341 = !{!342, !344}
!342 = distinct !{!342, !343, !"_RINvMNtCsfdHVUBLYipf_4core6resultINtB3_6ResultlNtNtNtB5_3num5error15TryFromIntErrorE7map_errNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorNCNvB1u_6narrow0EB1w_: %_0"}
!343 = distinct !{!343, !"_RINvMNtCsfdHVUBLYipf_4core6resultINtB3_6ResultlNtNtNtB5_3num5error15TryFromIntErrorE7map_errNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorNCNvB1u_6narrow0EB1w_"}
!344 = distinct !{!344, !345, !"_RNvNtCs9CuNn8IFgV9_7kernels3q166narrow: %_0"}
!345 = distinct !{!345, !"_RNvNtCs9CuNn8IFgV9_7kernels3q166narrow"}
!346 = !{!347}
!347 = distinct !{!347, !343, !"_RINvMNtCsfdHVUBLYipf_4core6resultINtB3_6ResultlNtNtNtB5_3num5error15TryFromIntErrorE7map_errNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorNCNvB1u_6narrow0EB1w_: %self"}
!348 = !{i64 -6061092097418001693}
!349 = !{!350}
!350 = distinct !{!350, !351, !"_RINvMNtCsfdHVUBLYipf_4core6optionINtB3_6OptionlE5ok_orNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorEBU_: %_0"}
!351 = distinct !{!351, !"_RINvMNtCsfdHVUBLYipf_4core6optionINtB3_6OptionlE5ok_orNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorEBU_"}
!352 = !{i64 -6238520624702235758}
!353 = !{!354}
!354 = distinct !{!354, !355, !"_RNvXsq_NtCsfdHVUBLYipf_4core6resultINtB5_6ResultlNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorEINtNtNtB7_3ops9try_trait12FromResidualIBy_zBL_EE13from_residualBP_: %_0"}
!355 = distinct !{!355, !"_RNvXsq_NtCsfdHVUBLYipf_4core6resultINtB5_6ResultlNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorEINtNtNtB7_3ops9try_trait12FromResidualIBy_zBL_EE13from_residualBP_"}
!356 = !{!357, !359}
!357 = distinct !{!357, !358, !"_RINvMNtCsfdHVUBLYipf_4core6resultINtB3_6ResultlNtNtNtB5_3num5error15TryFromIntErrorE7map_errNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorNCNvB1u_6narrow0EB1w_: %_0"}
!358 = distinct !{!358, !"_RINvMNtCsfdHVUBLYipf_4core6resultINtB3_6ResultlNtNtNtB5_3num5error15TryFromIntErrorE7map_errNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorNCNvB1u_6narrow0EB1w_"}
!359 = distinct !{!359, !360, !"_RNvNtCs9CuNn8IFgV9_7kernels3q166narrow: %_0"}
!360 = distinct !{!360, !"_RNvNtCs9CuNn8IFgV9_7kernels3q166narrow"}
!361 = !{!362}
!362 = distinct !{!362, !358, !"_RINvMNtCsfdHVUBLYipf_4core6resultINtB3_6ResultlNtNtNtB5_3num5error15TryFromIntErrorE7map_errNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorNCNvB1u_6narrow0EB1w_: %self"}
!363 = !{i64 -7586415543972226886}
!364 = !{!365}
!365 = distinct !{!365, !366, !"_RINvMNtCsfdHVUBLYipf_4core6resultINtB3_6ResultlNtNtNtB5_3num5error15TryFromIntErrorE7map_errNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorNCNvB1u_6narrow0EB1w_: %_0"}
!366 = distinct !{!366, !"_RINvMNtCsfdHVUBLYipf_4core6resultINtB3_6ResultlNtNtNtB5_3num5error15TryFromIntErrorE7map_errNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorNCNvB1u_6narrow0EB1w_"}
!367 = !{!368}
!368 = distinct !{!368, !366, !"_RINvMNtCsfdHVUBLYipf_4core6resultINtB3_6ResultlNtNtNtB5_3num5error15TryFromIntErrorE7map_errNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorNCNvB1u_6narrow0EB1w_: %self"}
!369 = !{i64 7562801263349313871}
!370 = !{i64 3574619640028613395}
!371 = !{!372}
!372 = distinct !{!372, !373, !"_RNvXsq_NtCsfdHVUBLYipf_4core6resultINtB5_6ResultnNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorEINtNtNtB7_3ops9try_trait12FromResidualIBy_zBL_EE13from_residualBP_: %_0"}
!373 = distinct !{!373, !"_RNvXsq_NtCsfdHVUBLYipf_4core6resultINtB5_6ResultnNtNtCs9CuNn8IFgV9_7kernels3q168Q16ErrorEINtNtNtB7_3ops9try_trait12FromResidualIBy_zBL_EE13from_residualBP_"}
!374 = !{i64 6007338356743011615}
!375 = !{i64 3171542750366492373}
!376 = !{i64 2987435718215727381}
!377 = !{!378}
!378 = distinct !{!378, !379, !"_RNCNvNtCs9CuNn8IFgV9_7kernels5crc3214checksum_table0B5_: %_3"}
!379 = distinct !{!379, !"_RNCNvNtCs9CuNn8IFgV9_7kernels5crc3214checksum_table0B5_"}
!380 = !{i64 4170027371533822539}
!381 = !{!382}
!382 = distinct !{!382, !383, !"_RNCNvNtCs9CuNn8IFgV9_7kernels5crc328checksum0B5_: %_3"}
!383 = distinct !{!383, !"_RNCNvNtCs9CuNn8IFgV9_7kernels5crc328checksum0B5_"}
!384 = !{i64 -8587583036698848826}
!385 = !{i64 -5970201617220680675}
!386 = !{i64 3136954008713658525}
!387 = !{i64 7607142093409293376}
!388 = !{!389}
!389 = distinct !{!389, !390, !"_RNvMNtCsfdHVUBLYipf_4core6resultINtB2_6ResultlNtNtNtB4_3num5error15TryFromIntErrorE6expectCs9CuNn8IFgV9_7kernels: %self"}
!390 = distinct !{!390, !"_RNvMNtCsfdHVUBLYipf_4core6resultINtB2_6ResultlNtNtNtB4_3num5error15TryFromIntErrorE6expectCs9CuNn8IFgV9_7kernels"}
!391 = !{i64 6243025106894187071}
!392 = !{i64 -5272050898573142713}
!393 = !{i64 -698379864126331096}
!394 = !{!395}
!395 = distinct !{!395, !396, !"_RNvNtCs9CuNn8IFgV9_7kernels8chacha2013initial_state: %_0"}
!396 = distinct !{!396, !"_RNvNtCs9CuNn8IFgV9_7kernels8chacha2013initial_state"}
!397 = !{!398}
!398 = distinct !{!398, !396, !"_RNvNtCs9CuNn8IFgV9_7kernels8chacha2013initial_state: %nonce"}
!399 = !{!395, !398}
!400 = !{!401}
!401 = distinct !{!401, !396, !"_RNvNtCs9CuNn8IFgV9_7kernels8chacha2013initial_state: %key"}
!402 = !{i64 465311247266160532}
!403 = !{!404, !406}
!404 = distinct !{!404, !405, !"_RINvNtCsfdHVUBLYipf_4core5slice20copy_from_slice_implmECs9CuNn8IFgV9_7kernels: %dest.0"}
!405 = distinct !{!405, !"_RINvNtCsfdHVUBLYipf_4core5slice20copy_from_slice_implmECs9CuNn8IFgV9_7kernels"}
!406 = distinct !{!406, !405, !"_RINvNtCsfdHVUBLYipf_4core5slice20copy_from_slice_implmECs9CuNn8IFgV9_7kernels: %src.0"}
!407 = !{!408}
!408 = distinct !{!408, !405, !"_RINvNtCsfdHVUBLYipf_4core5slice20copy_from_slice_implmECs9CuNn8IFgV9_7kernels: argument 2"}
!409 = !{i64 -4866414616221690955}
!410 = !{i64 -4200908300447034472}
!411 = !{i64 -4347755158707814148}
!412 = !{i64 5962210741669837399}
!413 = !{!414}
!414 = distinct !{!414, !415, !"_RNvMNtCs2EW9f0pCjTn_5alloc3vecINtB2_3VechE13with_capacityCs9CuNn8IFgV9_7kernels: %_0"}
!415 = distinct !{!415, !"_RNvMNtCs2EW9f0pCjTn_5alloc3vecINtB2_3VechE13with_capacityCs9CuNn8IFgV9_7kernels"}
!416 = !{!417, !414}
!417 = distinct !{!417, !418, !"_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels: %_0"}
!418 = distinct !{!418, !"_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels"}
!419 = !{!420}
!420 = distinct !{!420, !421, !"_RNvNtCs9CuNn8IFgV9_7kernels8chacha205block: %_0"}
!421 = distinct !{!421, !"_RNvNtCs9CuNn8IFgV9_7kernels8chacha205block"}
!422 = !{!423, !425}
!423 = distinct !{!423, !424, !"_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENtNtNtBa_6traits8iterator8Iterator3maphNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EB2E_: %_0"}
!424 = distinct !{!424, !"_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENtNtNtBa_6traits8iterator8Iterator3maphNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EB2E_"}
!425 = distinct !{!425, !424, !"_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENtNtNtBa_6traits8iterator8Iterator3maphNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EB2E_: %self"}
!426 = !{!427}
!427 = distinct !{!427, !428, !"_RINvXsj_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechEINtNtNtNtCsfdHVUBLYipf_4core4iter6traits7collect6ExtendhE6extendINtNtNtBP_8adapters3map3MapINtNtB1P_3zip3ZipINtNtNtBR_5slice4iter4IterhEINtNtNtBR_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3C_: %self"}
!428 = distinct !{!428, !"_RINvXsj_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechEINtNtNtNtCsfdHVUBLYipf_4core4iter6traits7collect6ExtendhE6extendINtNtNtBP_8adapters3map3MapINtNtB1P_3zip3ZipINtNtNtBR_5slice4iter4IterhEINtNtNtBR_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3C_"}
!429 = !{!430}
!430 = distinct !{!430, !428, !"_RINvXsj_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechEINtNtNtNtCsfdHVUBLYipf_4core4iter6traits7collect6ExtendhE6extendINtNtNtBP_8adapters3map3MapINtNtB1P_3zip3ZipINtNtNtBR_5slice4iter4IterhEINtNtNtBR_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3C_: %iter"}
!431 = !{!432}
!432 = distinct !{!432, !433, !"_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec11spec_extendINtB6_3VechEINtB4_10SpecExtendhINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB1j_3zip3ZipINtNtNtB1n_5slice4iter4IterhEINtNtNtB1n_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE11spec_extendB3v_: %self"}
!433 = distinct !{!433, !"_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec11spec_extendINtB6_3VechEINtB4_10SpecExtendhINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB1j_3zip3ZipINtNtNtB1n_5slice4iter4IterhEINtNtNtB1n_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE11spec_extendB3v_"}
!434 = !{!435}
!435 = distinct !{!435, !433, !"_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec11spec_extendINtB6_3VechEINtB4_10SpecExtendhINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB1j_3zip3ZipINtNtNtB1n_5slice4iter4IterhEINtNtNtB1n_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE11spec_extendB3v_: %iterator"}
!436 = !{!437}
!437 = distinct !{!437, !438, !"_RINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB13_3zip3ZipINtNtNtB17_5slice4iter4IterhEINtNtNtB17_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3f_: %self"}
!438 = distinct !{!438, !"_RINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB13_3zip3ZipINtNtNtB17_5slice4iter4IterhEINtNtNtB17_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3f_"}
!439 = !{!440}
!440 = distinct !{!440, !438, !"_RINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB13_3zip3ZipINtNtNtB17_5slice4iter4IterhEINtNtNtB17_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3f_: %iterator"}
!441 = !{!442, !437, !432, !427}
!442 = distinct !{!442, !443, !"_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels: %self"}
!443 = distinct !{!443, !"_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels"}
!444 = !{!440, !435, !430}
!445 = !{!437, !432, !427}
!446 = !{!447}
!447 = distinct !{!447, !448, !"_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator8for_eachNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3M_3VechE14extend_trustedB3_E0EB2h_: %self"}
!448 = distinct !{!448, !"_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator8for_eachNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3M_3VechE14extend_trustedB3_E0EB2h_"}
!449 = !{!450}
!450 = distinct !{!450, !451, !"_RINvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB6_3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator4folduNCINvNvB32_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4f_3VechE14extend_trustedBN_E0E0EB2n_: %self"}
!451 = distinct !{!451, !"_RINvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB6_3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator4folduNCINvNvB32_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4f_3VechE14extend_trustedBN_E0E0EB2n_"}
!452 = !{!453}
!453 = distinct !{!453, !454, !"_RINvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENtNtNtB9_6traits8iterator8Iterator4folduNCINvNtB7_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvB20_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4r_3VechE14extend_trustedINtB2J_3MapBM_B38_EE0E0E0EB3e_: %self"}
!454 = distinct !{!454, !"_RINvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENtNtNtB9_6traits8iterator8Iterator4folduNCINvNtB7_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvB20_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4r_3VechE14extend_trustedINtB2J_3MapBM_B38_EE0E0E0EB3e_"}
!455 = !{!456}
!456 = distinct !{!456, !457, !"_RINvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB6_3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EEINtB6_7ZipImplBX_B1p_E4folduNCINvNtB8_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBa_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4K_3VechE14extend_trustedINtB2y_3MapBN_B2X_EE0E0E0EB33_: %self"}
!457 = distinct !{!457, !"_RINvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB6_3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EEINtB6_7ZipImplBX_B1p_E4folduNCINvNtB8_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBa_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4K_3VechE14extend_trustedINtB2y_3MapBN_B2X_EE0E0E0EB33_"}
!458 = !{!459, !456, !453, !450, !447, !440, !435, !430}
!459 = distinct !{!459, !460, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator24___iterator_get_uncheckedCs9CuNn8IFgV9_7kernels: %self"}
!460 = distinct !{!460, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator24___iterator_get_uncheckedCs9CuNn8IFgV9_7kernels"}
!461 = !{!462, !463, !464, !465, !437, !432, !427}
!462 = distinct !{!462, !457, !"_RINvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB6_3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EEINtB6_7ZipImplBX_B1p_E4folduNCINvNtB8_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBa_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4K_3VechE14extend_trustedINtB2y_3MapBN_B2X_EE0E0E0EB33_: %f"}
!463 = distinct !{!463, !454, !"_RINvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENtNtNtB9_6traits8iterator8Iterator4folduNCINvNtB7_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvB20_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4r_3VechE14extend_trustedINtB2J_3MapBM_B38_EE0E0E0EB3e_: %f"}
!464 = distinct !{!464, !451, !"_RINvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB6_3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator4folduNCINvNvB32_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4f_3VechE14extend_trustedBN_E0E0EB2n_: %g"}
!465 = distinct !{!465, !448, !"_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator8for_eachNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3M_3VechE14extend_trustedB3_E0EB2h_: %f"}
!466 = !{!467}
!467 = distinct !{!467, !468, !"_RNCINvNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtB8_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB2O_3VechE14extend_trustedINtB4_3MapINtNtB6_3zip3ZipINtNtNtBa_5slice4iter4IterhEINtNtNtBa_5array4iter8IntoIterhKj40_EEB11_EE0E0E0B17_: %elt.0"}
!468 = distinct !{!468, !"_RNCINvNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtB8_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB2O_3VechE14extend_trustedINtB4_3MapINtNtB6_3zip3ZipINtNtNtBa_5slice4iter4IterhEINtNtNtBa_5array4iter8IntoIterhKj40_EEB11_EE0E0E0B17_"}
!469 = !{!470, !472, !467}
!470 = distinct !{!470, !471, !"_RNvXs2o_NtNtCsfdHVUBLYipf_4core3ops3bitRhINtB6_6BitXorhE6bitxor: %self"}
!471 = distinct !{!471, !"_RNvXs2o_NtNtCsfdHVUBLYipf_4core3ops3bitRhINtB6_6BitXorhE6bitxor"}
!472 = distinct !{!472, !473, !"_RNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0B5_: %_2.0"}
!473 = distinct !{!473, !"_RNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0B5_"}
!474 = !{!475, !456, !462, !453, !463, !450, !464, !447, !465, !437, !440, !432, !435, !427, !430}
!475 = distinct !{!475, !468, !"_RNCINvNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtB8_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB2O_3VechE14extend_trustedINtB4_3MapINtNtB6_3zip3ZipINtNtNtBa_5slice4iter4IterhEINtNtNtBa_5array4iter8IntoIterhKj40_EEB11_EE0E0E0B17_: %_1"}
!476 = !{!477, !479, !475, !467, !456, !462, !453, !463, !450, !464, !447, !465, !437, !440, !432, !435, !427, !430}
!477 = distinct !{!477, !478, !"_RNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB8_3VechE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB15_3zip3ZipINtNtNtB19_5slice4iter4IterhEINtNtNtB19_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0B3h_: %_1"}
!478 = distinct !{!478, !"_RNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB8_3VechE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB15_3zip3ZipINtNtNtB19_5slice4iter4IterhEINtNtNtB19_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0B3h_"}
!479 = distinct !{!479, !480, !"_RNCINvNvNtNtNtNtCsfdHVUBLYipf_4core4iter6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB1p_3VechE14extend_trustedINtNtNtBc_8adapters3map3MapINtNtB2n_3zip3ZipINtNtNtBe_5slice4iter4IterhEINtNtNtBe_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0E0B4a_: %_1"}
!480 = distinct !{!480, !"_RNCINvNvNtNtNtNtCsfdHVUBLYipf_4core4iter6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB1p_3VechE14extend_trustedINtNtNtBc_8adapters3map3MapINtNtB2n_3zip3ZipINtNtNtBe_5slice4iter4IterhEINtNtNtBe_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0E0B4a_"}
!481 = !{!482, !484, !486, !488, !490, !456, !462, !453, !463, !450, !464, !447, !465, !440, !435, !430}
!482 = distinct !{!482, !483, !"_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec15set_len_on_dropNtB4_12SetLenOnDropNtNtNtCsfdHVUBLYipf_4core3ops4drop4Drop4drop: %self"}
!483 = distinct !{!483, !"_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec15set_len_on_dropNtB4_12SetLenOnDropNtNtNtCsfdHVUBLYipf_4core3ops4drop4Drop4drop"}
!484 = distinct !{!484, !485, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNtNtNtCs2EW9f0pCjTn_5alloc3vec15set_len_on_drop12SetLenOnDropECs9CuNn8IFgV9_7kernels: %_1"}
!485 = distinct !{!485, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNtNtNtCs2EW9f0pCjTn_5alloc3vec15set_len_on_drop12SetLenOnDropECs9CuNn8IFgV9_7kernels"}
!486 = distinct !{!486, !487, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtBK_3VechE14extend_trustedINtNtNtNtB4_4iter8adapters3map3MapINtNtB1H_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0EB3B_: %_1"}
!487 = distinct !{!487, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtBK_3VechE14extend_trustedINtNtNtNtB4_4iter8adapters3map3MapINtNtB1H_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0EB3B_"}
!488 = distinct !{!488, !489, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvNvNtNtNtNtB4_4iter6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB1L_3VechE14extend_trustedINtNtNtBO_8adapters3map3MapINtNtB2J_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0E0EB4w_: %_1"}
!489 = distinct !{!489, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvNvNtNtNtNtB4_4iter6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB1L_3VechE14extend_trustedINtNtNtBO_8adapters3map3MapINtNtB2J_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0E0EB4w_"}
!490 = distinct !{!490, !491, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvNtNtNtB4_4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBK_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3a_3VechE14extend_trustedINtBG_3MapINtNtBI_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EEB1n_EE0E0E0EB1t_: %_1"}
!491 = distinct !{!491, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvNtNtNtB4_4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBK_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3a_3VechE14extend_trustedINtBG_3MapINtNtBI_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EEB1n_EE0E0E0EB1t_"}
!492 = !{i64 -6056518421049921720}
!493 = !{i8 0, i8 3}
!494 = !{i64 -8718160980656537551}
!495 = !{!496}
!496 = distinct !{!496, !497, !"_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec21spec_from_iter_nestedINtB6_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantEINtB4_18SpecFromIterNestedB13_INtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB2l_5slice4iter4IterfENCNvMB15_B13_11per_channel0EE9from_iterB17_: %iterator"}
!497 = distinct !{!497, !"_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec21spec_from_iter_nestedINtB6_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantEINtB4_18SpecFromIterNestedB13_INtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB2l_5slice4iter4IterfENCNvMB15_B13_11per_channel0EE9from_iterB17_"}
!498 = !{!499, !496}
!499 = distinct !{!499, !497, !"_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec21spec_from_iter_nestedINtB6_3VecNtNtCs9CuNn8IFgV9_7kernels5quant7RequantEINtB4_18SpecFromIterNestedB13_INtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtNtB2l_5slice4iter4IterfENCNvMB15_B13_11per_channel0EE9from_iterB17_: %_0"}
!500 = !{!501, !503, !496}
!501 = distinct !{!501, !502, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterfENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %self"}
!502 = distinct !{!502, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterfENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels"}
!503 = distinct !{!503, !504, !"_RNvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB5_3MapINtNtNtBb_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1t_7Requant11per_channel0ENtNtNtB9_6traits8iterator8Iterator9size_hintB1v_: %self"}
!504 = distinct !{!504, !"_RNvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB5_3MapINtNtNtBb_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1t_7Requant11per_channel0ENtNtNtB9_6traits8iterator8Iterator9size_hintB1v_"}
!505 = !{!506, !507, !499}
!506 = distinct !{!506, !502, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterfENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %_0"}
!507 = distinct !{!507, !504, !"_RNvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB5_3MapINtNtNtBb_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1t_7Requant11per_channel0ENtNtNtB9_6traits8iterator8Iterator9size_hintB1v_: %_0"}
!508 = !{!509, !499, !496}
!509 = distinct !{!509, !510, !"_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels: %_0"}
!510 = distinct !{!510, !"_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels"}
!511 = !{!499}
!512 = !{i64 9058765050443385577}
!513 = !{!514}
!514 = distinct !{!514, !515, !"_RNvXsh_NtNtCsfdHVUBLYipf_4core3num5errorNtB5_12IntErrorKindNtNtB9_3fmt5Debug3fmt: %self"}
!515 = distinct !{!515, !"_RNvXsh_NtNtCsfdHVUBLYipf_4core3num5errorNtB5_12IntErrorKindNtNtB9_3fmt5Debug3fmt"}
!516 = !{i8 0, i8 6}
!517 = !{!518}
!518 = distinct !{!518, !515, !"_RNvXsh_NtNtCsfdHVUBLYipf_4core3num5errorNtB5_12IntErrorKindNtNtB9_3fmt5Debug3fmt: %f"}
!519 = !{i64 -4690666525344551045}
!520 = !{i64 3335038410674423268}
!521 = !{i64 -2045535368421645309}
!522 = !{i64 -8493571234227491091}
!523 = !{i64 6715666356227404316}
!524 = !{!525}
!525 = distinct !{!525, !526, !"_RINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB13_3zip3ZipINtNtNtB17_5slice4iter4IterhEINtNtNtB17_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3f_: %self"}
!526 = distinct !{!526, !"_RINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB13_3zip3ZipINtNtNtB17_5slice4iter4IterhEINtNtNtB17_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3f_"}
!527 = !{!528}
!528 = distinct !{!528, !526, !"_RINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB6_3VechE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB13_3zip3ZipINtNtNtB17_5slice4iter4IterhEINtNtNtB17_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EEB3f_: %iterator"}
!529 = !{!530, !532, !534, !536, !538, !528}
!530 = distinct !{!530, !531, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterhENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %self"}
!531 = distinct !{!531, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterhENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels"}
!532 = distinct !{!532, !533, !"_RNvYINtNtNtCsfdHVUBLYipf_4core5slice4iter4IterhENtNtNtNtB9_4iter8adapters3zip27TrustedRandomAccessNoCoerce4sizeCs9CuNn8IFgV9_7kernels: %self"}
!533 = distinct !{!533, !"_RNvYINtNtNtCsfdHVUBLYipf_4core5slice4iter4IterhENtNtNtNtB9_4iter8adapters3zip27TrustedRandomAccessNoCoerce4sizeCs9CuNn8IFgV9_7kernels"}
!534 = distinct !{!534, !535, !"_RNvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EEINtB5_7ZipImplBW_B1o_E9size_hintCs9CuNn8IFgV9_7kernels: %self"}
!535 = distinct !{!535, !"_RNvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EEINtB5_7ZipImplBW_B1o_E9size_hintCs9CuNn8IFgV9_7kernels"}
!536 = distinct !{!536, !537, !"_RNvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB4_3ZipINtNtNtBa_5slice4iter4IterhEINtNtNtBa_5array4iter8IntoIterhKj40_EENtNtNtB8_6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %self"}
!537 = distinct !{!537, !"_RNvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB4_3ZipINtNtNtBa_5slice4iter4IterhEINtNtNtBa_5array4iter8IntoIterhKj40_EENtNtNtB8_6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels"}
!538 = distinct !{!538, !539, !"_RNvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB5_3MapINtNtB7_3zip3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtB9_6traits8iterator8Iterator9size_hintB2m_: %self"}
!539 = distinct !{!539, !"_RNvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB5_3MapINtNtB7_3zip3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtB9_6traits8iterator8Iterator9size_hintB2m_"}
!540 = !{!541, !542, !543, !544, !525}
!541 = distinct !{!541, !531, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterhENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %_0"}
!542 = distinct !{!542, !535, !"_RNvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EEINtB5_7ZipImplBW_B1o_E9size_hintCs9CuNn8IFgV9_7kernels: %_0"}
!543 = distinct !{!543, !537, !"_RNvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB4_3ZipINtNtNtBa_5slice4iter4IterhEINtNtNtBa_5array4iter8IntoIterhKj40_EENtNtNtB8_6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %_0"}
!544 = distinct !{!544, !539, !"_RNvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB5_3MapINtNtB7_3zip3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtB9_6traits8iterator8Iterator9size_hintB2m_: %_0"}
!545 = !{!546, !548, !534, !536, !538, !528}
!546 = distinct !{!546, !547, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %self"}
!547 = distinct !{!547, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels"}
!548 = distinct !{!548, !549, !"_RNvYINtNtNtCsfdHVUBLYipf_4core5array4iter8IntoIterhKj40_ENtNtNtNtB9_4iter8adapters3zip27TrustedRandomAccessNoCoerce4sizeCs9CuNn8IFgV9_7kernels: %self"}
!549 = distinct !{!549, !"_RNvYINtNtNtCsfdHVUBLYipf_4core5array4iter8IntoIterhKj40_ENtNtNtNtB9_4iter8adapters3zip27TrustedRandomAccessNoCoerce4sizeCs9CuNn8IFgV9_7kernels"}
!550 = !{!551, !542, !543, !544, !525}
!551 = distinct !{!551, !547, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %_0"}
!552 = !{!553, !525}
!553 = distinct !{!553, !554, !"_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels: %self"}
!554 = distinct !{!554, !"_RNvMs_NtCs2EW9f0pCjTn_5alloc3vecINtB4_3VechE7reserveCs9CuNn8IFgV9_7kernels"}
!555 = !{!556}
!556 = distinct !{!556, !557, !"_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator8for_eachNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3M_3VechE14extend_trustedB3_E0EB2h_: %self"}
!557 = distinct !{!557, !"_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator8for_eachNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3M_3VechE14extend_trustedB3_E0EB2h_"}
!558 = !{!559}
!559 = distinct !{!559, !560, !"_RINvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB6_3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator4folduNCINvNvB32_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4f_3VechE14extend_trustedBN_E0E0EB2n_: %self"}
!560 = distinct !{!560, !"_RINvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB6_3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator4folduNCINvNvB32_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4f_3VechE14extend_trustedBN_E0E0EB2n_"}
!561 = !{!562}
!562 = distinct !{!562, !563, !"_RINvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENtNtNtB9_6traits8iterator8Iterator4folduNCINvNtB7_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvB20_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4r_3VechE14extend_trustedINtB2J_3MapBM_B38_EE0E0E0EB3e_: %self"}
!563 = distinct !{!563, !"_RINvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENtNtNtB9_6traits8iterator8Iterator4folduNCINvNtB7_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvB20_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4r_3VechE14extend_trustedINtB2J_3MapBM_B38_EE0E0E0EB3e_"}
!564 = !{!565}
!565 = distinct !{!565, !566, !"_RINvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB6_3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EEINtB6_7ZipImplBX_B1p_E4folduNCINvNtB8_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBa_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4K_3VechE14extend_trustedINtB2y_3MapBN_B2X_EE0E0E0EB33_: %self"}
!566 = distinct !{!566, !"_RINvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB6_3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EEINtB6_7ZipImplBX_B1p_E4folduNCINvNtB8_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBa_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4K_3VechE14extend_trustedINtB2y_3MapBN_B2X_EE0E0E0EB33_"}
!567 = !{!565, !562, !559, !556, !528}
!568 = !{!569, !570, !571, !572, !525}
!569 = distinct !{!569, !566, !"_RINvXs2_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB6_3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EEINtB6_7ZipImplBX_B1p_E4folduNCINvNtB8_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBa_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4K_3VechE14extend_trustedINtB2y_3MapBN_B2X_EE0E0E0EB33_: %f"}
!570 = distinct !{!570, !563, !"_RINvXs_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3zipINtB5_3ZipINtNtNtBb_5slice4iter4IterhEINtNtNtBb_5array4iter8IntoIterhKj40_EENtNtNtB9_6traits8iterator8Iterator4folduNCINvNtB7_3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvB20_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4r_3VechE14extend_trustedINtB2J_3MapBM_B38_EE0E0E0EB3e_: %f"}
!571 = distinct !{!571, !560, !"_RINvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB6_3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator4folduNCINvNvB32_8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB4f_3VechE14extend_trustedBN_E0E0EB2n_: %g"}
!572 = distinct !{!572, !557, !"_RINvYINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB8_3zip3ZipINtNtNtBc_5slice4iter4IterhEINtNtNtBc_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0ENtNtNtBa_6traits8iterator8Iterator8for_eachNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3M_3VechE14extend_trustedB3_E0EB2h_: %f"}
!573 = !{!574, !565, !562, !559, !556, !528}
!574 = distinct !{!574, !575, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator24___iterator_get_uncheckedCs9CuNn8IFgV9_7kernels: %self"}
!575 = distinct !{!575, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator24___iterator_get_uncheckedCs9CuNn8IFgV9_7kernels"}
!576 = !{!577}
!577 = distinct !{!577, !578, !"_RNCINvNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtB8_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB2O_3VechE14extend_trustedINtB4_3MapINtNtB6_3zip3ZipINtNtNtBa_5slice4iter4IterhEINtNtNtBa_5array4iter8IntoIterhKj40_EEB11_EE0E0E0B17_: %elt.0"}
!578 = distinct !{!578, !"_RNCINvNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtB8_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB2O_3VechE14extend_trustedINtB4_3MapINtNtB6_3zip3ZipINtNtNtBa_5slice4iter4IterhEINtNtNtBa_5array4iter8IntoIterhKj40_EEB11_EE0E0E0B17_"}
!579 = !{!580, !582, !577}
!580 = distinct !{!580, !581, !"_RNvXs2o_NtNtCsfdHVUBLYipf_4core3ops3bitRhINtB6_6BitXorhE6bitxor: %self"}
!581 = distinct !{!581, !"_RNvXs2o_NtNtCsfdHVUBLYipf_4core3ops3bitRhINtB6_6BitXorhE6bitxor"}
!582 = distinct !{!582, !583, !"_RNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0B5_: %_2.0"}
!583 = distinct !{!583, !"_RNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0B5_"}
!584 = !{!585, !565, !569, !562, !570, !559, !571, !556, !572, !525, !528}
!585 = distinct !{!585, !578, !"_RNCINvNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtB8_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB2O_3VechE14extend_trustedINtB4_3MapINtNtB6_3zip3ZipINtNtNtBa_5slice4iter4IterhEINtNtNtBa_5array4iter8IntoIterhKj40_EEB11_EE0E0E0B17_: %_1"}
!586 = !{!587, !589, !585, !577, !565, !569, !562, !570, !559, !571, !556, !572, !525, !528}
!587 = distinct !{!587, !588, !"_RNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB8_3VechE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB15_3zip3ZipINtNtNtB19_5slice4iter4IterhEINtNtNtB19_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0B3h_: %_1"}
!588 = distinct !{!588, !"_RNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB8_3VechE14extend_trustedINtNtNtNtCsfdHVUBLYipf_4core4iter8adapters3map3MapINtNtB15_3zip3ZipINtNtNtB19_5slice4iter4IterhEINtNtNtB19_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0B3h_"}
!589 = distinct !{!589, !590, !"_RNCINvNvNtNtNtNtCsfdHVUBLYipf_4core4iter6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB1p_3VechE14extend_trustedINtNtNtBc_8adapters3map3MapINtNtB2n_3zip3ZipINtNtNtBe_5slice4iter4IterhEINtNtNtBe_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0E0B4a_: %_1"}
!590 = distinct !{!590, !"_RNCINvNvNtNtNtNtCsfdHVUBLYipf_4core4iter6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB1p_3VechE14extend_trustedINtNtNtBc_8adapters3map3MapINtNtB2n_3zip3ZipINtNtNtBe_5slice4iter4IterhEINtNtNtBe_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0E0B4a_"}
!591 = !{!592, !594, !596, !598, !600, !565, !569, !562, !570, !559, !571, !556, !572, !528}
!592 = distinct !{!592, !593, !"_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec15set_len_on_dropNtB4_12SetLenOnDropNtNtNtCsfdHVUBLYipf_4core3ops4drop4Drop4drop: %self"}
!593 = distinct !{!593, !"_RNvXs_NtNtCs2EW9f0pCjTn_5alloc3vec15set_len_on_dropNtB4_12SetLenOnDropNtNtNtCsfdHVUBLYipf_4core3ops4drop4Drop4drop"}
!594 = distinct !{!594, !595, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNtNtNtCs2EW9f0pCjTn_5alloc3vec15set_len_on_drop12SetLenOnDropECs9CuNn8IFgV9_7kernels: %_1"}
!595 = distinct !{!595, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNtNtNtCs2EW9f0pCjTn_5alloc3vec15set_len_on_drop12SetLenOnDropECs9CuNn8IFgV9_7kernels"}
!596 = distinct !{!596, !597, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtBK_3VechE14extend_trustedINtNtNtNtB4_4iter8adapters3map3MapINtNtB1H_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0EB3B_: %_1"}
!597 = distinct !{!597, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtBK_3VechE14extend_trustedINtNtNtNtB4_4iter8adapters3map3MapINtNtB1H_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0EB3B_"}
!598 = distinct !{!598, !599, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvNvNtNtNtNtB4_4iter6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB1L_3VechE14extend_trustedINtNtNtBO_8adapters3map3MapINtNtB2J_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0E0EB4w_: %_1"}
!599 = distinct !{!599, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvNvNtNtNtNtB4_4iter6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB1L_3VechE14extend_trustedINtNtNtBO_8adapters3map3MapINtNtB2J_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EENCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0EE0E0EB4w_"}
!600 = distinct !{!600, !601, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvNtNtNtB4_4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBK_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3a_3VechE14extend_trustedINtBG_3MapINtNtBI_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EEB1n_EE0E0E0EB1t_: %_1"}
!601 = distinct !{!601, !"_RINvNtCsfdHVUBLYipf_4core3ptr9drop_glueNCINvNtNtNtB4_4iter8adapters3map8map_foldTRhhEhuNCNvNtCs9CuNn8IFgV9_7kernels8chacha207encrypt0NCINvNvNtNtNtBK_6traits8iterator8Iterator8for_each4callhNCINvMsk_NtCs2EW9f0pCjTn_5alloc3vecINtB3a_3VechE14extend_trustedINtBG_3MapINtNtBI_3zip3ZipINtNtNtB4_5slice4iter4IterhEINtNtNtB4_5array4iter8IntoIterhKj40_EEB1n_EE0E0E0EB1t_"}
!602 = !{i64 -4808387482601672897}
!603 = !{!604, !606}
!604 = distinct !{!604, !605, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterfENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %self"}
!605 = distinct !{!605, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterfENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels"}
!606 = distinct !{!606, !607, !"_RNvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB5_3MapINtNtNtBb_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1t_7Requant11per_channel0ENtNtNtB9_6traits8iterator8Iterator9size_hintB1v_: %self"}
!607 = distinct !{!607, !"_RNvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB5_3MapINtNtNtBb_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1t_7Requant11per_channel0ENtNtNtB9_6traits8iterator8Iterator9size_hintB1v_"}
!608 = !{!609, !610}
!609 = distinct !{!609, !605, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterfENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %_0"}
!610 = distinct !{!610, !607, !"_RNvXs0_NtNtNtCsfdHVUBLYipf_4core4iter8adapters3mapINtB5_3MapINtNtNtBb_5slice4iter4IterfENCNvMNtCs9CuNn8IFgV9_7kernels5quantNtB1t_7Requant11per_channel0ENtNtNtB9_6traits8iterator8Iterator9size_hintB1v_: %_0"}
!611 = !{!612}
!612 = distinct !{!612, !613, !"_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels: %_0"}
!613 = distinct !{!613, !"_RNvMs8_NtCs2EW9f0pCjTn_5alloc7raw_vecNtB5_11RawVecInner15try_allocate_inCs9CuNn8IFgV9_7kernels"}
!614 = !{i64 6656101775595546575}
!615 = !{!616}
!616 = distinct !{!616, !617, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %self"}
!617 = distinct !{!617, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels"}
!618 = !{!619}
!619 = distinct !{!619, !617, !"_RNvXs3_NtNtCsfdHVUBLYipf_4core5array4iterINtB5_8IntoIterhKj40_ENtNtNtNtB9_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %_0"}
!620 = !{i64 -581999986715523748}
!621 = !{!622}
!622 = distinct !{!622, !623, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterhENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %self"}
!623 = distinct !{!623, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterhENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels"}
!624 = !{!625}
!625 = distinct !{!625, !623, !"_RNvXs2J_NtNtCsfdHVUBLYipf_4core5slice4iterINtB6_4IterhENtNtNtNtBa_4iter6traits8iterator8Iterator9size_hintCs9CuNn8IFgV9_7kernels: %_0"}
