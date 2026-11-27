; GENERATED from crates/recant-lift/tests/data/clang_c99/structs.c (sha256=f8296ea8ae7ae734786d10f3de2aaa3c749953a46cb6cd1215f9d13087485e55, body_sha256=e8621a944680ff16603833874b1cea1176f9426418244de393a9e02a3ca6824f, flags=--target=riscv32 -march=rv32im) by crates/recant-lift (recant-clang-ir); do not edit
; ModuleID = 'structs.c'
source_filename = "structs.c"
target datalayout = "e-m:e-p:32:32-i64:64-n32-S128"
target triple = "riscv32-unknown-unknown"

%struct.inner_t = type { %struct.pair_t, i32 }
%struct.pair_t = type { i32, i32 }

; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: readwrite)
define dso_local i32 @pid_step_q15(ptr noalias noundef align 4 captures(none) dereferenceable(28) %0, i32 noundef %1, i32 noundef %2) local_unnamed_addr #0 {
  %4 = sub nsw i32 %1, %2
  %5 = getelementptr inbounds nuw i8, ptr %0, i32 16
  %6 = load i32, ptr %5, align 4, !tbaa !6
  %7 = sub nsw i32 %4, %6
  %8 = getelementptr inbounds nuw i8, ptr %0, i32 12
  %9 = load i32, ptr %8, align 4, !tbaa !11
  %10 = add nsw i32 %9, %4
  %11 = getelementptr inbounds nuw i8, ptr %0, i32 20
  %12 = load i32, ptr %11, align 4, !tbaa !12
  %13 = getelementptr inbounds nuw i8, ptr %0, i32 24
  %14 = load i32, ptr %13, align 4, !tbaa !13
  %15 = icmp slt i32 %10, %12
  %16 = tail call i32 @llvm.smin.i32(i32 %10, i32 %14)
  %17 = select i1 %15, i32 %12, i32 %16
  store i32 %17, ptr %8, align 4, !tbaa !11
  store i32 %4, ptr %5, align 4, !tbaa !6
  %18 = load i32, ptr %0, align 4, !tbaa !14
  %19 = mul nsw i32 %18, %4
  %20 = ashr i32 %19, 15
  %21 = getelementptr inbounds nuw i8, ptr %0, i32 4
  %22 = load i32, ptr %21, align 4, !tbaa !15
  %23 = mul nsw i32 %22, %17
  %24 = ashr i32 %23, 15
  %25 = getelementptr inbounds nuw i8, ptr %0, i32 8
  %26 = load i32, ptr %25, align 4, !tbaa !16
  %27 = mul nsw i32 %26, %7
  %28 = ashr i32 %27, 15
  %29 = add nsw i32 %24, %20
  %30 = add nsw i32 %29, %28
  %31 = icmp slt i32 %30, %12
  %32 = tail call i32 @llvm.smin.i32(i32 %30, i32 %14)
  %33 = select i1 %31, i32 %12, i32 %32
  ret i32 %33
}

; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: readwrite)
define dso_local void @chacha_qr_struct(ptr noalias noundef align 4 captures(none) dereferenceable(16) %0) local_unnamed_addr #0 {
  %2 = load i32, ptr %0, align 4, !tbaa !17
  %3 = getelementptr inbounds nuw i8, ptr %0, i32 4
  %4 = load i32, ptr %3, align 4, !tbaa !17
  %5 = getelementptr inbounds nuw i8, ptr %0, i32 8
  %6 = load i32, ptr %5, align 4, !tbaa !17
  %7 = getelementptr inbounds nuw i8, ptr %0, i32 12
  %8 = load i32, ptr %7, align 4, !tbaa !17
  %9 = add i32 %4, %2
  %10 = xor i32 %8, %9
  %11 = tail call noundef i32 @llvm.fshl.i32(i32 %10, i32 %10, i32 16)
  %12 = add i32 %11, %6
  %13 = xor i32 %12, %4
  %14 = tail call noundef i32 @llvm.fshl.i32(i32 %13, i32 %13, i32 12)
  %15 = add i32 %14, %9
  %16 = xor i32 %15, %11
  %17 = tail call noundef i32 @llvm.fshl.i32(i32 %16, i32 %16, i32 8)
  %18 = add i32 %17, %12
  %19 = xor i32 %18, %14
  %20 = tail call noundef i32 @llvm.fshl.i32(i32 %19, i32 %19, i32 7)
  store i32 %15, ptr %0, align 4, !tbaa !17
  store i32 %20, ptr %3, align 4, !tbaa !17
  store i32 %18, ptr %5, align 4, !tbaa !17
  store i32 %17, ptr %7, align 4, !tbaa !17
  ret void
}

; Function Attrs: nofree norecurse nosync nounwind memory(argmem: readwrite)
define dso_local i32 @crc32_ctx_buf4(ptr noalias noundef align 4 captures(none) dereferenceable(8) %0, ptr noalias noundef readonly align 1 captures(none) dereferenceable(4) %1) local_unnamed_addr #1 {
  %3 = load i32, ptr %0, align 4, !tbaa !18
  br label %8

4:                                                ; preds = %25
  store i32 %22, ptr %0, align 4, !tbaa !18
  %5 = getelementptr inbounds nuw i8, ptr %0, i32 4
  %6 = load i32, ptr %5, align 4, !tbaa !20
  %7 = add i32 %6, 4
  store i32 %7, ptr %5, align 4, !tbaa !20
  ret i32 %22

8:                                                ; preds = %2, %25
  %9 = phi i32 [ 0, %2 ], [ %26, %25 ]
  %10 = phi i32 [ %3, %2 ], [ %22, %25 ]
  %11 = getelementptr inbounds nuw i8, ptr %1, i32 %9
  %12 = load i8, ptr %11, align 1, !tbaa !21
  %13 = zext i8 %12 to i32
  %14 = xor i32 %10, %13
  br label %15

15:                                               ; preds = %15, %8
  %16 = phi i32 [ 0, %8 ], [ %23, %15 ]
  %17 = phi i32 [ %14, %8 ], [ %22, %15 ]
  %18 = lshr i32 %17, 1
  %19 = and i32 %17, 1
  %20 = icmp eq i32 %19, 0
  %21 = select i1 %20, i32 0, i32 -306674912
  %22 = xor i32 %21, %18
  %23 = add nuw nsw i32 %16, 1
  %24 = icmp eq i32 %23, 8
  br i1 %24, label %25, label %15, !llvm.loop !22

25:                                               ; preds = %15
  %26 = add nuw nsw i32 %9, 1
  %27 = icmp eq i32 %26, 4
  br i1 %27, label %4, label %8, !llvm.loop !24
}

; Function Attrs: nofree norecurse nosync nounwind memory(argmem: read)
define dso_local i32 @fir4_ctx_q15(ptr noalias noundef readonly align 4 captures(none) dereferenceable(16) %0, ptr noalias noundef readonly align 2 captures(none) dereferenceable(8) %1) local_unnamed_addr #2 {
  %3 = getelementptr inbounds nuw i8, ptr %0, i32 8
  %4 = load i32, ptr %3, align 4, !tbaa !25
  %5 = getelementptr inbounds nuw i8, ptr %0, i32 12
  %6 = load i32, ptr %5, align 4, !tbaa !27
  %7 = and i32 %6, 15
  br label %9

8:                                                ; preds = %9
  ret i32 %20

9:                                                ; preds = %2, %9
  %10 = phi i32 [ %4, %2 ], [ %20, %9 ]
  %11 = phi i32 [ 0, %2 ], [ %21, %9 ]
  %12 = getelementptr inbounds nuw i16, ptr %1, i32 %11
  %13 = load i16, ptr %12, align 2, !tbaa !28
  %14 = sext i16 %13 to i32
  %15 = getelementptr inbounds nuw [4 x i16], ptr %0, i32 0, i32 %11
  %16 = load i16, ptr %15, align 2, !tbaa !28
  %17 = sext i16 %16 to i32
  %18 = mul nsw i32 %17, %14
  %19 = ashr i32 %18, %7
  %20 = add nsw i32 %19, %10
  %21 = add nuw nsw i32 %11, 1
  %22 = icmp eq i32 %21, 4
  br i1 %22, label %8, label %9, !llvm.loop !30
}

; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: readwrite)
define dso_local void @vec2_mix(ptr noalias noundef align 4 captures(none) dereferenceable(12) %0, i32 noundef %1, i32 noundef %2) local_unnamed_addr #0 {
  %4 = load i32, ptr %0, align 4, !tbaa !31
  %5 = xor i32 %4, %1
  %6 = getelementptr inbounds nuw i8, ptr %0, i32 4
  %7 = load i32, ptr %6, align 4, !tbaa !33
  %8 = add i32 %7, %2
  %9 = tail call noundef i32 @llvm.fshl.i32(i32 %8, i32 %8, i32 5)
  %10 = add i32 %9, %5
  store i32 %10, ptr %0, align 4, !tbaa !31
  %11 = tail call noundef i32 @llvm.fshl.i32(i32 %5, i32 %5, i32 11)
  %12 = xor i32 %8, %11
  store i32 %12, ptr %6, align 4, !tbaa !33
  %13 = getelementptr inbounds nuw i8, ptr %0, i32 8
  %14 = load i16, ptr %13, align 4, !tbaa !34
  %15 = trunc i32 %1 to i16
  %16 = and i16 %15, 255
  %17 = add i16 %14, %16
  store i16 %17, ptr %13, align 4, !tbaa !34
  %18 = getelementptr inbounds nuw i8, ptr %0, i32 10
  %19 = load i16, ptr %18, align 2, !tbaa !35
  %20 = trunc i32 %2 to i16
  %21 = xor i16 %19, %20
  store i16 %21, ptr %18, align 2, !tbaa !35
  ret void
}

; Function Attrs: nofree norecurse nosync nounwind memory(argmem: readwrite)
define dso_local void @nested_pair_xor(ptr noalias noundef align 4 captures(none) dereferenceable(52) %0) local_unnamed_addr #1 {
  %2 = getelementptr inbounds nuw i8, ptr %0, i32 48
  %3 = load i32, ptr %2, align 4, !tbaa !36
  br label %7

4:                                                ; preds = %7
  %5 = tail call noundef i32 @llvm.fshl.i32(i32 %3, i32 %3, i32 7)
  %6 = xor i32 %20, %5
  store i32 %6, ptr %2, align 4, !tbaa !36
  ret void

7:                                                ; preds = %1, %7
  %8 = phi i32 [ 0, %1 ], [ %20, %7 ]
  %9 = phi i32 [ 0, %1 ], [ %21, %7 ]
  %10 = getelementptr inbounds nuw [4 x %struct.inner_t], ptr %0, i32 0, i32 %9
  %11 = load i32, ptr %10, align 4, !tbaa !38
  %12 = getelementptr inbounds nuw i8, ptr %10, i32 4
  %13 = load i32, ptr %12, align 4, !tbaa !40
  %14 = add i32 %13, %3
  %15 = xor i32 %14, %11
  store i32 %15, ptr %10, align 4, !tbaa !38
  %16 = tail call noundef i32 @llvm.fshl.i32(i32 %15, i32 %15, i32 5)
  %17 = getelementptr inbounds nuw i8, ptr %10, i32 8
  %18 = load i32, ptr %17, align 4, !tbaa !41
  %19 = xor i32 %16, %18
  store i32 %19, ptr %17, align 4, !tbaa !41
  %20 = xor i32 %19, %8
  %21 = add nuw nsw i32 %9, 1
  %22 = icmp eq i32 %21, 4
  br i1 %22, label %4, label %7, !llvm.loop !42
}

; Function Attrs: nocallback nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.fshl.i32(i32, i32, i32) #3

; Function Attrs: nocallback nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.smin.i32(i32, i32) #3

attributes #0 = { mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: readwrite) "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="generic-rv32" "target-features"="+32bit,+m,+relax,+zmmul,-a,-b,-c,-d,-e,-experimental-p,-experimental-smctr,-experimental-ssctr,-experimental-svukte,-experimental-xqccmp,-experimental-xqcia,-experimental-xqciac,-experimental-xqcibi,-experimental-xqcibm,-experimental-xqcicli,-experimental-xqcicm,-experimental-xqcics,-experimental-xqcicsr,-experimental-xqciint,-experimental-xqciio,-experimental-xqcilb,-experimental-xqcili,-experimental-xqcilia,-experimental-xqcilo,-experimental-xqcilsm,-experimental-xqcisim,-experimental-xqcisls,-experimental-xqcisync,-experimental-xrivosvisni,-experimental-xrivosvizip,-experimental-xsfmclic,-experimental-xsfsclic,-experimental-zalasr,-experimental-zicfilp,-experimental-zicfiss,-experimental-zvbc32e,-experimental-zvkgs,-experimental-zvqdotq,-f,-h,-q,-sdext,-sdtrig,-sha,-shcounterenw,-shgatpa,-shlcofideleg,-shtvala,-shvsatpa,-shvstvala,-shvstvecd,-smaia,-smcdeleg,-smcntrpmf,-smcsrind,-smdbltrp,-smepmp,-smmpm,-smnpm,-smrnmi,-smstateen,-ssaia,-ssccfg,-ssccptr,-sscofpmf,-sscounterenw,-sscsrind,-ssdbltrp,-ssnpm,-sspm,-ssqosid,-ssstateen,-ssstrict,-sstc,-sstvala,-sstvecd,-ssu64xl,-supm,-svade,-svadu,-svbare,-svinval,-svnapot,-svpbmt,-svvptc,-v,-xandesbfhcvt,-xandesperf,-xandesvbfhcvt,-xandesvdot,-xandesvpackfph,-xandesvsintload,-xcvalu,-xcvbi,-xcvbitmanip,-xcvelw,-xcvmac,-xcvmem,-xcvsimd,-xmipscbop,-xmipscmov,-xmipslsp,-xsfcease,-xsfmm128t,-xsfmm16t,-xsfmm32a16f,-xsfmm32a32f,-xsfmm32a8f,-xsfmm32a8i,-xsfmm32t,-xsfmm64a64f,-xsfmm64t,-xsfmmbase,-xsfvcp,-xsfvfnrclipxfqf,-xsfvfwmaccqqq,-xsfvqmaccdod,-xsfvqmaccqoq,-xsifivecdiscarddlone,-xsifivecflushdlone,-xtheadba,-xtheadbb,-xtheadbs,-xtheadcmo,-xtheadcondmov,-xtheadfmemidx,-xtheadmac,-xtheadmemidx,-xtheadmempair,-xtheadsync,-xtheadvdot,-xventanacondops,-xwchc,-za128rs,-za64rs,-zaamo,-zabha,-zacas,-zalrsc,-zama16b,-zawrs,-zba,-zbb,-zbc,-zbkb,-zbkc,-zbkx,-zbs,-zca,-zcb,-zcd,-zce,-zcf,-zclsd,-zcmop,-zcmp,-zcmt,-zdinx,-zfa,-zfbfmin,-zfh,-zfhmin,-zfinx,-zhinx,-zhinxmin,-zic64b,-zicbom,-zicbop,-zicboz,-ziccamoa,-ziccamoc,-ziccif,-zicclsm,-ziccrse,-zicntr,-zicond,-zicsr,-zifencei,-zihintntl,-zihintpause,-zihpm,-zilsd,-zimop,-zk,-zkn,-zknd,-zkne,-zknh,-zkr,-zks,-zksed,-zksh,-zkt,-ztso,-zvbb,-zvbc,-zve32f,-zve32x,-zve64d,-zve64f,-zve64x,-zvfbfmin,-zvfbfwma,-zvfh,-zvfhmin,-zvkb,-zvkg,-zvkn,-zvknc,-zvkned,-zvkng,-zvknha,-zvknhb,-zvks,-zvksc,-zvksed,-zvksg,-zvksh,-zvkt,-zvl1024b,-zvl128b,-zvl16384b,-zvl2048b,-zvl256b,-zvl32768b,-zvl32b,-zvl4096b,-zvl512b,-zvl64b,-zvl65536b,-zvl8192b" }
attributes #1 = { nofree norecurse nosync nounwind memory(argmem: readwrite) "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="generic-rv32" "target-features"="+32bit,+m,+relax,+zmmul,-a,-b,-c,-d,-e,-experimental-p,-experimental-smctr,-experimental-ssctr,-experimental-svukte,-experimental-xqccmp,-experimental-xqcia,-experimental-xqciac,-experimental-xqcibi,-experimental-xqcibm,-experimental-xqcicli,-experimental-xqcicm,-experimental-xqcics,-experimental-xqcicsr,-experimental-xqciint,-experimental-xqciio,-experimental-xqcilb,-experimental-xqcili,-experimental-xqcilia,-experimental-xqcilo,-experimental-xqcilsm,-experimental-xqcisim,-experimental-xqcisls,-experimental-xqcisync,-experimental-xrivosvisni,-experimental-xrivosvizip,-experimental-xsfmclic,-experimental-xsfsclic,-experimental-zalasr,-experimental-zicfilp,-experimental-zicfiss,-experimental-zvbc32e,-experimental-zvkgs,-experimental-zvqdotq,-f,-h,-q,-sdext,-sdtrig,-sha,-shcounterenw,-shgatpa,-shlcofideleg,-shtvala,-shvsatpa,-shvstvala,-shvstvecd,-smaia,-smcdeleg,-smcntrpmf,-smcsrind,-smdbltrp,-smepmp,-smmpm,-smnpm,-smrnmi,-smstateen,-ssaia,-ssccfg,-ssccptr,-sscofpmf,-sscounterenw,-sscsrind,-ssdbltrp,-ssnpm,-sspm,-ssqosid,-ssstateen,-ssstrict,-sstc,-sstvala,-sstvecd,-ssu64xl,-supm,-svade,-svadu,-svbare,-svinval,-svnapot,-svpbmt,-svvptc,-v,-xandesbfhcvt,-xandesperf,-xandesvbfhcvt,-xandesvdot,-xandesvpackfph,-xandesvsintload,-xcvalu,-xcvbi,-xcvbitmanip,-xcvelw,-xcvmac,-xcvmem,-xcvsimd,-xmipscbop,-xmipscmov,-xmipslsp,-xsfcease,-xsfmm128t,-xsfmm16t,-xsfmm32a16f,-xsfmm32a32f,-xsfmm32a8f,-xsfmm32a8i,-xsfmm32t,-xsfmm64a64f,-xsfmm64t,-xsfmmbase,-xsfvcp,-xsfvfnrclipxfqf,-xsfvfwmaccqqq,-xsfvqmaccdod,-xsfvqmaccqoq,-xsifivecdiscarddlone,-xsifivecflushdlone,-xtheadba,-xtheadbb,-xtheadbs,-xtheadcmo,-xtheadcondmov,-xtheadfmemidx,-xtheadmac,-xtheadmemidx,-xtheadmempair,-xtheadsync,-xtheadvdot,-xventanacondops,-xwchc,-za128rs,-za64rs,-zaamo,-zabha,-zacas,-zalrsc,-zama16b,-zawrs,-zba,-zbb,-zbc,-zbkb,-zbkc,-zbkx,-zbs,-zca,-zcb,-zcd,-zce,-zcf,-zclsd,-zcmop,-zcmp,-zcmt,-zdinx,-zfa,-zfbfmin,-zfh,-zfhmin,-zfinx,-zhinx,-zhinxmin,-zic64b,-zicbom,-zicbop,-zicboz,-ziccamoa,-ziccamoc,-ziccif,-zicclsm,-ziccrse,-zicntr,-zicond,-zicsr,-zifencei,-zihintntl,-zihintpause,-zihpm,-zilsd,-zimop,-zk,-zkn,-zknd,-zkne,-zknh,-zkr,-zks,-zksed,-zksh,-zkt,-ztso,-zvbb,-zvbc,-zve32f,-zve32x,-zve64d,-zve64f,-zve64x,-zvfbfmin,-zvfbfwma,-zvfh,-zvfhmin,-zvkb,-zvkg,-zvkn,-zvknc,-zvkned,-zvkng,-zvknha,-zvknhb,-zvks,-zvksc,-zvksed,-zvksg,-zvksh,-zvkt,-zvl1024b,-zvl128b,-zvl16384b,-zvl2048b,-zvl256b,-zvl32768b,-zvl32b,-zvl4096b,-zvl512b,-zvl64b,-zvl65536b,-zvl8192b" }
attributes #2 = { nofree norecurse nosync nounwind memory(argmem: read) "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="generic-rv32" "target-features"="+32bit,+m,+relax,+zmmul,-a,-b,-c,-d,-e,-experimental-p,-experimental-smctr,-experimental-ssctr,-experimental-svukte,-experimental-xqccmp,-experimental-xqcia,-experimental-xqciac,-experimental-xqcibi,-experimental-xqcibm,-experimental-xqcicli,-experimental-xqcicm,-experimental-xqcics,-experimental-xqcicsr,-experimental-xqciint,-experimental-xqciio,-experimental-xqcilb,-experimental-xqcili,-experimental-xqcilia,-experimental-xqcilo,-experimental-xqcilsm,-experimental-xqcisim,-experimental-xqcisls,-experimental-xqcisync,-experimental-xrivosvisni,-experimental-xrivosvizip,-experimental-xsfmclic,-experimental-xsfsclic,-experimental-zalasr,-experimental-zicfilp,-experimental-zicfiss,-experimental-zvbc32e,-experimental-zvkgs,-experimental-zvqdotq,-f,-h,-q,-sdext,-sdtrig,-sha,-shcounterenw,-shgatpa,-shlcofideleg,-shtvala,-shvsatpa,-shvstvala,-shvstvecd,-smaia,-smcdeleg,-smcntrpmf,-smcsrind,-smdbltrp,-smepmp,-smmpm,-smnpm,-smrnmi,-smstateen,-ssaia,-ssccfg,-ssccptr,-sscofpmf,-sscounterenw,-sscsrind,-ssdbltrp,-ssnpm,-sspm,-ssqosid,-ssstateen,-ssstrict,-sstc,-sstvala,-sstvecd,-ssu64xl,-supm,-svade,-svadu,-svbare,-svinval,-svnapot,-svpbmt,-svvptc,-v,-xandesbfhcvt,-xandesperf,-xandesvbfhcvt,-xandesvdot,-xandesvpackfph,-xandesvsintload,-xcvalu,-xcvbi,-xcvbitmanip,-xcvelw,-xcvmac,-xcvmem,-xcvsimd,-xmipscbop,-xmipscmov,-xmipslsp,-xsfcease,-xsfmm128t,-xsfmm16t,-xsfmm32a16f,-xsfmm32a32f,-xsfmm32a8f,-xsfmm32a8i,-xsfmm32t,-xsfmm64a64f,-xsfmm64t,-xsfmmbase,-xsfvcp,-xsfvfnrclipxfqf,-xsfvfwmaccqqq,-xsfvqmaccdod,-xsfvqmaccqoq,-xsifivecdiscarddlone,-xsifivecflushdlone,-xtheadba,-xtheadbb,-xtheadbs,-xtheadcmo,-xtheadcondmov,-xtheadfmemidx,-xtheadmac,-xtheadmemidx,-xtheadmempair,-xtheadsync,-xtheadvdot,-xventanacondops,-xwchc,-za128rs,-za64rs,-zaamo,-zabha,-zacas,-zalrsc,-zama16b,-zawrs,-zba,-zbb,-zbc,-zbkb,-zbkc,-zbkx,-zbs,-zca,-zcb,-zcd,-zce,-zcf,-zclsd,-zcmop,-zcmp,-zcmt,-zdinx,-zfa,-zfbfmin,-zfh,-zfhmin,-zfinx,-zhinx,-zhinxmin,-zic64b,-zicbom,-zicbop,-zicboz,-ziccamoa,-ziccamoc,-ziccif,-zicclsm,-ziccrse,-zicntr,-zicond,-zicsr,-zifencei,-zihintntl,-zihintpause,-zihpm,-zilsd,-zimop,-zk,-zkn,-zknd,-zkne,-zknh,-zkr,-zks,-zksed,-zksh,-zkt,-ztso,-zvbb,-zvbc,-zve32f,-zve32x,-zve64d,-zve64f,-zve64x,-zvfbfmin,-zvfbfwma,-zvfh,-zvfhmin,-zvkb,-zvkg,-zvkn,-zvknc,-zvkned,-zvkng,-zvknha,-zvknhb,-zvks,-zvksc,-zvksed,-zvksg,-zvksh,-zvkt,-zvl1024b,-zvl128b,-zvl16384b,-zvl2048b,-zvl256b,-zvl32768b,-zvl32b,-zvl4096b,-zvl512b,-zvl64b,-zvl65536b,-zvl8192b" }
attributes #3 = { nocallback nofree nosync nounwind speculatable willreturn memory(none) }

!llvm.module.flags = !{!0, !1, !2, !4}
!llvm.ident = !{!5}

!0 = !{i32 1, !"wchar_size", i32 4}
!1 = !{i32 1, !"target-abi", !"ilp32"}
!2 = !{i32 6, !"riscv-isa", !3}
!3 = !{!"rv32i2p1_m2p0_zmmul1p0"}
!4 = !{i32 8, !"SmallDataLimit", i32 0}
!5 = !{!"Ubuntu clang version 21.1.8 (6ubuntu1)"}
!6 = !{!7, !8, i64 16}
!7 = !{!"", !8, i64 0, !8, i64 4, !8, i64 8, !8, i64 12, !8, i64 16, !8, i64 20, !8, i64 24}
!8 = !{!"int", !9, i64 0}
!9 = !{!"omnipotent char", !10, i64 0}
!10 = !{!"Simple C/C++ TBAA"}
!11 = !{!7, !8, i64 12}
!12 = !{!7, !8, i64 20}
!13 = !{!7, !8, i64 24}
!14 = !{!7, !8, i64 0}
!15 = !{!7, !8, i64 4}
!16 = !{!7, !8, i64 8}
!17 = !{!8, !8, i64 0}
!18 = !{!19, !8, i64 0}
!19 = !{!"", !8, i64 0, !8, i64 4}
!20 = !{!19, !8, i64 4}
!21 = !{!9, !9, i64 0}
!22 = distinct !{!22, !23}
!23 = !{!"llvm.loop.unroll.disable"}
!24 = distinct !{!24, !23}
!25 = !{!26, !8, i64 8}
!26 = !{!"", !9, i64 0, !8, i64 8, !8, i64 12}
!27 = !{!26, !8, i64 12}
!28 = !{!29, !29, i64 0}
!29 = !{!"short", !9, i64 0}
!30 = distinct !{!30, !23}
!31 = !{!32, !8, i64 0}
!32 = !{!"", !8, i64 0, !8, i64 4, !29, i64 8, !29, i64 10}
!33 = !{!32, !8, i64 4}
!34 = !{!32, !29, i64 8}
!35 = !{!32, !29, i64 10}
!36 = !{!37, !8, i64 48}
!37 = !{!"", !9, i64 0, !8, i64 48}
!38 = !{!39, !8, i64 0}
!39 = !{!"", !19, i64 0, !8, i64 8}
!40 = !{!39, !8, i64 4}
!41 = !{!39, !8, i64 8}
!42 = distinct !{!42, !23}
