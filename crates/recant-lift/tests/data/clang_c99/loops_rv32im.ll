; GENERATED from crates/recant-lift/tests/data/clang_c99/loops.c (sha256=c8c53884788f18ae36ddb0826433b5f138cfd6677787770a1d57a2326d511753, body_sha256=6c5d22a058fca02793906da9c3ca2d3e37044ce12dd3554f6af5bd397dc3975d, flags=--target=riscv32 -march=rv32im) by crates/recant-lift (recant-clang-ir); do not edit
; ModuleID = 'loops.c'
source_filename = "loops.c"
target datalayout = "e-m:e-p:32:32-i64:64-n32-S128"
target triple = "riscv32-unknown-unknown"

; Function Attrs: nofree norecurse nosync nounwind memory(argmem: read)
define dso_local i32 @crc32_len16(i32 noundef %0, ptr noalias noundef readonly align 1 captures(none) dereferenceable(16) %1, i32 noundef %2) local_unnamed_addr #0 {
  %4 = tail call i32 @llvm.umin.i32(i32 %2, i32 16)
  %5 = icmp eq i32 %2, 0
  br i1 %5, label %6, label %8

6:                                                ; preds = %15, %3
  %7 = phi i32 [ %0, %3 ], [ %25, %15 ]
  ret i32 %7

8:                                                ; preds = %3, %15
  %9 = phi i32 [ %16, %15 ], [ 0, %3 ]
  %10 = phi i32 [ %25, %15 ], [ %0, %3 ]
  %11 = getelementptr inbounds nuw i8, ptr %1, i32 %9
  %12 = load i8, ptr %11, align 1, !tbaa !6
  %13 = zext i8 %12 to i32
  %14 = xor i32 %10, %13
  br label %18

15:                                               ; preds = %18
  %16 = add nuw nsw i32 %9, 1
  %17 = icmp eq i32 %16, %4
  br i1 %17, label %6, label %8, !llvm.loop !9

18:                                               ; preds = %8, %18
  %19 = phi i32 [ 0, %8 ], [ %26, %18 ]
  %20 = phi i32 [ %14, %8 ], [ %25, %18 ]
  %21 = lshr i32 %20, 1
  %22 = and i32 %20, 1
  %23 = icmp eq i32 %22, 0
  %24 = select i1 %23, i32 0, i32 -306674912
  %25 = xor i32 %24, %21
  %26 = add nuw nsw i32 %19, 1
  %27 = icmp eq i32 %26, 8
  br i1 %27, label %15, label %18, !llvm.loop !11
}

; Function Attrs: nofree norecurse nosync nounwind memory(argmem: read)
define dso_local i32 @adler32_len16(i32 noundef %0, ptr noalias noundef readonly align 1 captures(none) dereferenceable(16) %1, i32 noundef %2) local_unnamed_addr #0 {
  %4 = and i32 %0, 65535
  %5 = lshr i32 %0, 16
  %6 = tail call i32 @llvm.umin.i32(i32 %2, i32 16)
  %7 = icmp eq i32 %2, 0
  br i1 %7, label %8, label %13

8:                                                ; preds = %13, %3
  %9 = phi i32 [ %4, %3 ], [ %23, %13 ]
  %10 = phi i32 [ %5, %3 ], [ %27, %13 ]
  %11 = shl nuw i32 %10, 16
  %12 = or i32 %11, %9
  ret i32 %12

13:                                               ; preds = %3, %13
  %14 = phi i32 [ %28, %13 ], [ 0, %3 ]
  %15 = phi i32 [ %27, %13 ], [ %5, %3 ]
  %16 = phi i32 [ %23, %13 ], [ %4, %3 ]
  %17 = getelementptr inbounds nuw i8, ptr %1, i32 %14
  %18 = load i8, ptr %17, align 1, !tbaa !6
  %19 = zext i8 %18 to i32
  %20 = add nuw nsw i32 %16, %19
  %21 = icmp ugt i32 %20, 65520
  %22 = add nsw i32 %20, -65521
  %23 = select i1 %21, i32 %22, i32 %20
  %24 = add nuw nsw i32 %23, %15
  %25 = icmp ugt i32 %24, 65520
  %26 = add nsw i32 %24, -65521
  %27 = select i1 %25, i32 %26, i32 %24
  %28 = add nuw nsw i32 %14, 1
  %29 = icmp eq i32 %28, %6
  br i1 %29, label %8, label %13, !llvm.loop !12
}

; Function Attrs: nofree norecurse nosync nounwind memory(argmem: read)
define dso_local range(i32 0, 65280) i32 @fletcher16_len16(ptr noalias noundef readonly align 1 captures(none) dereferenceable(16) %0, i32 noundef %1) local_unnamed_addr #0 {
  %3 = tail call i32 @llvm.umin.i32(i32 %1, i32 16)
  %4 = icmp eq i32 %1, 0
  br i1 %4, label %8, label %10

5:                                                ; preds = %10
  %6 = shl nuw nsw i32 %24, 8
  %7 = or i32 %6, %20
  br label %8

8:                                                ; preds = %5, %2
  %9 = phi i32 [ 0, %2 ], [ %7, %5 ]
  ret i32 %9

10:                                               ; preds = %2, %10
  %11 = phi i32 [ %25, %10 ], [ 0, %2 ]
  %12 = phi i32 [ %24, %10 ], [ 0, %2 ]
  %13 = phi i32 [ %20, %10 ], [ 0, %2 ]
  %14 = getelementptr inbounds nuw i8, ptr %0, i32 %11
  %15 = load i8, ptr %14, align 1, !tbaa !6
  %16 = zext i8 %15 to i32
  %17 = add nuw nsw i32 %13, %16
  %18 = icmp ugt i32 %17, 254
  %19 = add nsw i32 %17, -255
  %20 = select i1 %18, i32 %19, i32 %17
  %21 = add nuw nsw i32 %20, %12
  %22 = icmp ugt i32 %21, 254
  %23 = add nsw i32 %21, -255
  %24 = select i1 %22, i32 %23, i32 %21
  %25 = add nuw nsw i32 %11, 1
  %26 = icmp eq i32 %25, %3
  br i1 %26, label %5, label %10, !llvm.loop !13
}

; Function Attrs: nofree norecurse nosync nounwind memory(argmem: read)
define dso_local i32 @fnv1a_len16(ptr noalias noundef readonly align 1 captures(none) dereferenceable(16) %0, i32 noundef %1) local_unnamed_addr #0 {
  %3 = tail call i32 @llvm.umin.i32(i32 %1, i32 16)
  %4 = icmp eq i32 %1, 0
  br i1 %4, label %5, label %7

5:                                                ; preds = %7, %2
  %6 = phi i32 [ -2128831035, %2 ], [ %14, %7 ]
  ret i32 %6

7:                                                ; preds = %2, %7
  %8 = phi i32 [ %15, %7 ], [ 0, %2 ]
  %9 = phi i32 [ %14, %7 ], [ -2128831035, %2 ]
  %10 = getelementptr inbounds nuw i8, ptr %0, i32 %8
  %11 = load i8, ptr %10, align 1, !tbaa !6
  %12 = zext i8 %11 to i32
  %13 = xor i32 %9, %12
  %14 = mul i32 %13, 16777619
  %15 = add nuw nsw i32 %8, 1
  %16 = icmp eq i32 %15, %3
  br i1 %16, label %5, label %7, !llvm.loop !14
}

; Function Attrs: nofree norecurse nosync nounwind memory(argmem: read)
define dso_local i32 @fir_q15_n8(ptr noalias noundef readonly align 2 captures(none) dereferenceable(16) %0, ptr noalias noundef readonly align 2 captures(none) dereferenceable(16) %1, i32 noundef %2) local_unnamed_addr #0 {
  %4 = tail call i32 @llvm.umin.i32(i32 %2, i32 8)
  %5 = icmp eq i32 %2, 0
  br i1 %5, label %6, label %8

6:                                                ; preds = %8, %3
  %7 = phi i32 [ 0, %3 ], [ %19, %8 ]
  ret i32 %7

8:                                                ; preds = %3, %8
  %9 = phi i32 [ %20, %8 ], [ 0, %3 ]
  %10 = phi i32 [ %19, %8 ], [ 0, %3 ]
  %11 = getelementptr inbounds nuw i16, ptr %0, i32 %9
  %12 = load i16, ptr %11, align 2, !tbaa !15
  %13 = sext i16 %12 to i32
  %14 = getelementptr inbounds nuw i16, ptr %1, i32 %9
  %15 = load i16, ptr %14, align 2, !tbaa !15
  %16 = sext i16 %15 to i32
  %17 = mul nsw i32 %16, %13
  %18 = ashr i32 %17, 15
  %19 = add nsw i32 %18, %10
  %20 = add nuw nsw i32 %9, 1
  %21 = icmp eq i32 %20, %4
  br i1 %21, label %6, label %8, !llvm.loop !17
}

; Function Attrs: nofree norecurse nosync nounwind memory(argmem: read)
define dso_local i32 @dot_n8(ptr noalias noundef readonly align 4 captures(none) dereferenceable(32) %0, ptr noalias noundef readonly align 4 captures(none) dereferenceable(32) %1, i32 noundef %2) local_unnamed_addr #0 {
  %4 = tail call i32 @llvm.umin.i32(i32 %2, i32 8)
  %5 = icmp eq i32 %2, 0
  br i1 %5, label %6, label %8

6:                                                ; preds = %8, %3
  %7 = phi i32 [ 0, %3 ], [ %16, %8 ]
  ret i32 %7

8:                                                ; preds = %3, %8
  %9 = phi i32 [ %17, %8 ], [ 0, %3 ]
  %10 = phi i32 [ %16, %8 ], [ 0, %3 ]
  %11 = getelementptr inbounds nuw i32, ptr %0, i32 %9
  %12 = load i32, ptr %11, align 4, !tbaa !18
  %13 = getelementptr inbounds nuw i32, ptr %1, i32 %9
  %14 = load i32, ptr %13, align 4, !tbaa !18
  %15 = mul i32 %14, %12
  %16 = add i32 %15, %10
  %17 = add nuw nsw i32 %9, 1
  %18 = icmp eq i32 %17, %4
  br i1 %18, label %6, label %8, !llvm.loop !20
}

; Function Attrs: nofree norecurse nosync nounwind memory(argmem: read)
define dso_local i32 @max_n8(ptr noalias noundef readonly align 4 captures(none) dereferenceable(32) %0, i32 noundef %1) local_unnamed_addr #0 {
  %3 = tail call i32 @llvm.umin.i32(i32 %1, i32 8)
  %4 = icmp eq i32 %1, 0
  br i1 %4, label %5, label %7

5:                                                ; preds = %7, %2
  %6 = phi i32 [ 0, %2 ], [ %12, %7 ]
  ret i32 %6

7:                                                ; preds = %2, %7
  %8 = phi i32 [ %13, %7 ], [ 0, %2 ]
  %9 = phi i32 [ %12, %7 ], [ 0, %2 ]
  %10 = getelementptr inbounds nuw i32, ptr %0, i32 %8
  %11 = load i32, ptr %10, align 4, !tbaa !18
  %12 = tail call i32 @llvm.umax.i32(i32 %11, i32 %9)
  %13 = add nuw nsw i32 %8, 1
  %14 = icmp eq i32 %13, %3
  br i1 %14, label %5, label %7, !llvm.loop !21
}

; Function Attrs: nocallback nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.umin.i32(i32, i32) #1

; Function Attrs: nocallback nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.umax.i32(i32, i32) #1

attributes #0 = { nofree norecurse nosync nounwind memory(argmem: read) "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="generic-rv32" "target-features"="+32bit,+m,+relax,+zmmul,-a,-b,-c,-d,-e,-experimental-p,-experimental-smctr,-experimental-ssctr,-experimental-svukte,-experimental-xqccmp,-experimental-xqcia,-experimental-xqciac,-experimental-xqcibi,-experimental-xqcibm,-experimental-xqcicli,-experimental-xqcicm,-experimental-xqcics,-experimental-xqcicsr,-experimental-xqciint,-experimental-xqciio,-experimental-xqcilb,-experimental-xqcili,-experimental-xqcilia,-experimental-xqcilo,-experimental-xqcilsm,-experimental-xqcisim,-experimental-xqcisls,-experimental-xqcisync,-experimental-xrivosvisni,-experimental-xrivosvizip,-experimental-xsfmclic,-experimental-xsfsclic,-experimental-zalasr,-experimental-zicfilp,-experimental-zicfiss,-experimental-zvbc32e,-experimental-zvkgs,-experimental-zvqdotq,-f,-h,-q,-sdext,-sdtrig,-sha,-shcounterenw,-shgatpa,-shlcofideleg,-shtvala,-shvsatpa,-shvstvala,-shvstvecd,-smaia,-smcdeleg,-smcntrpmf,-smcsrind,-smdbltrp,-smepmp,-smmpm,-smnpm,-smrnmi,-smstateen,-ssaia,-ssccfg,-ssccptr,-sscofpmf,-sscounterenw,-sscsrind,-ssdbltrp,-ssnpm,-sspm,-ssqosid,-ssstateen,-ssstrict,-sstc,-sstvala,-sstvecd,-ssu64xl,-supm,-svade,-svadu,-svbare,-svinval,-svnapot,-svpbmt,-svvptc,-v,-xandesbfhcvt,-xandesperf,-xandesvbfhcvt,-xandesvdot,-xandesvpackfph,-xandesvsintload,-xcvalu,-xcvbi,-xcvbitmanip,-xcvelw,-xcvmac,-xcvmem,-xcvsimd,-xmipscbop,-xmipscmov,-xmipslsp,-xsfcease,-xsfmm128t,-xsfmm16t,-xsfmm32a16f,-xsfmm32a32f,-xsfmm32a8f,-xsfmm32a8i,-xsfmm32t,-xsfmm64a64f,-xsfmm64t,-xsfmmbase,-xsfvcp,-xsfvfnrclipxfqf,-xsfvfwmaccqqq,-xsfvqmaccdod,-xsfvqmaccqoq,-xsifivecdiscarddlone,-xsifivecflushdlone,-xtheadba,-xtheadbb,-xtheadbs,-xtheadcmo,-xtheadcondmov,-xtheadfmemidx,-xtheadmac,-xtheadmemidx,-xtheadmempair,-xtheadsync,-xtheadvdot,-xventanacondops,-xwchc,-za128rs,-za64rs,-zaamo,-zabha,-zacas,-zalrsc,-zama16b,-zawrs,-zba,-zbb,-zbc,-zbkb,-zbkc,-zbkx,-zbs,-zca,-zcb,-zcd,-zce,-zcf,-zclsd,-zcmop,-zcmp,-zcmt,-zdinx,-zfa,-zfbfmin,-zfh,-zfhmin,-zfinx,-zhinx,-zhinxmin,-zic64b,-zicbom,-zicbop,-zicboz,-ziccamoa,-ziccamoc,-ziccif,-zicclsm,-ziccrse,-zicntr,-zicond,-zicsr,-zifencei,-zihintntl,-zihintpause,-zihpm,-zilsd,-zimop,-zk,-zkn,-zknd,-zkne,-zknh,-zkr,-zks,-zksed,-zksh,-zkt,-ztso,-zvbb,-zvbc,-zve32f,-zve32x,-zve64d,-zve64f,-zve64x,-zvfbfmin,-zvfbfwma,-zvfh,-zvfhmin,-zvkb,-zvkg,-zvkn,-zvknc,-zvkned,-zvkng,-zvknha,-zvknhb,-zvks,-zvksc,-zvksed,-zvksg,-zvksh,-zvkt,-zvl1024b,-zvl128b,-zvl16384b,-zvl2048b,-zvl256b,-zvl32768b,-zvl32b,-zvl4096b,-zvl512b,-zvl64b,-zvl65536b,-zvl8192b" }
attributes #1 = { nocallback nofree nosync nounwind speculatable willreturn memory(none) }

!llvm.module.flags = !{!0, !1, !2, !4}
!llvm.ident = !{!5}

!0 = !{i32 1, !"wchar_size", i32 4}
!1 = !{i32 1, !"target-abi", !"ilp32"}
!2 = !{i32 6, !"riscv-isa", !3}
!3 = !{!"rv32i2p1_m2p0_zmmul1p0"}
!4 = !{i32 8, !"SmallDataLimit", i32 0}
!5 = !{!"Ubuntu clang version 21.1.8 (6ubuntu1)"}
!6 = !{!7, !7, i64 0}
!7 = !{!"omnipotent char", !8, i64 0}
!8 = !{!"Simple C/C++ TBAA"}
!9 = distinct !{!9, !10}
!10 = !{!"llvm.loop.unroll.disable"}
!11 = distinct !{!11, !10}
!12 = distinct !{!12, !10}
!13 = distinct !{!13, !10}
!14 = distinct !{!14, !10}
!15 = !{!16, !16, i64 0}
!16 = !{!"short", !7, i64 0}
!17 = distinct !{!17, !10}
!18 = !{!19, !19, i64 0}
!19 = !{!"int", !7, i64 0}
!20 = distinct !{!20, !10}
!21 = distinct !{!21, !10}
