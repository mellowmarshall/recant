; ModuleID = '/home/logan/.t3/userdata/antigravity-tmp/ac0a3dfd6ddd/run-oNWEA3/tmp80vzsa0_/refused.c'
source_filename = "refused.c"
target datalayout = "e-m:e-p:32:32-i64:64-n32-S128"
target triple = "riscv32-unknown-unknown"

; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(none)
define dso_local noundef float @fmul(float noundef %0, float noundef %1) local_unnamed_addr #0 !dbg !17 {
    #dbg_value(float %0, !23, !DIExpression(), !25)
    #dbg_value(float %1, !24, !DIExpression(), !25)
  %3 = fmul float %0, %1, !dbg !26
  ret float %3, !dbg !27
}

; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(none)
define dso_local i32 @to_int(double noundef %0) local_unnamed_addr #0 !dbg !28 {
    #dbg_value(double %0, !33, !DIExpression(), !34)
  %2 = fmul double %0, 2.000000e+00, !dbg !35
  %3 = fptosi double %2 to i32, !dbg !36
  ret i32 %3, !dbg !37
}

; Function Attrs: nofree norecurse nosync nounwind
define dso_local i32 @vsum(i32 noundef %0, ...) local_unnamed_addr #1 !dbg !38 {
  %2 = alloca ptr, align 4, !DIAssignID !51
    #dbg_assign(i1 poison, !43, !DIExpression(), !51, ptr %2, !DIExpression(), !52)
    #dbg_value(i32 %0, !42, !DIExpression(), !52)
  call void @llvm.lifetime.start.p0(i64 4, ptr nonnull %2) #6, !dbg !53
  call void @llvm.va_start.p0(ptr nonnull %2), !dbg !54
    #dbg_value(i32 0, !48, !DIExpression(), !52)
    #dbg_value(i32 0, !49, !DIExpression(), !55)
    #dbg_value(i32 0, !49, !DIExpression(), !55)
    #dbg_value(i32 0, !48, !DIExpression(), !52)
  %3 = icmp sgt i32 %0, 0, !dbg !56
  br i1 %3, label %4, label %6, !dbg !58

4:                                                ; preds = %1
  %5 = load ptr, ptr %2, align 4
  br label %8, !dbg !58

6:                                                ; preds = %8, %1
  %7 = phi i32 [ 0, %1 ], [ %14, %8 ], !dbg !52
  call void @llvm.va_end.p0(ptr %2), !dbg !59
  call void @llvm.lifetime.end.p0(i64 4, ptr nonnull %2) #6, !dbg !60
  ret i32 %7, !dbg !61

8:                                                ; preds = %4, %8
  %9 = phi i32 [ %15, %8 ], [ 0, %4 ]
  %10 = phi i32 [ %14, %8 ], [ 0, %4 ]
  %11 = phi ptr [ %12, %8 ], [ %5, %4 ]
    #dbg_value(i32 %9, !49, !DIExpression(), !55)
    #dbg_value(i32 %10, !48, !DIExpression(), !52)
  %12 = getelementptr inbounds nuw i8, ptr %11, i32 4, !dbg !62
  store ptr %12, ptr %2, align 4, !dbg !62, !DIAssignID !63
    #dbg_assign(ptr %12, !43, !DIExpression(), !63, ptr %2, !DIExpression(), !52)
  %13 = load i32, ptr %11, align 4, !dbg !62, !tbaa !64
  %14 = add nsw i32 %13, %10, !dbg !68
    #dbg_value(i32 %14, !48, !DIExpression(), !52)
  %15 = add nuw nsw i32 %9, 1, !dbg !69
    #dbg_value(i32 %15, !49, !DIExpression(), !55)
  %16 = icmp eq i32 %15, %0, !dbg !56
  br i1 %16, label %6, label %8, !dbg !58, !llvm.loop !70
}

; Function Attrs: mustprogress nocallback nofree nosync nounwind willreturn memory(argmem: readwrite)
declare void @llvm.lifetime.start.p0(i64 immarg, ptr captures(none)) #2

; Function Attrs: mustprogress nocallback nofree nosync nounwind willreturn
declare void @llvm.va_start.p0(ptr) #3

; Function Attrs: mustprogress nocallback nofree nosync nounwind willreturn memory(argmem: readwrite)
declare void @llvm.lifetime.end.p0(i64 immarg, ptr captures(none)) #2

; Function Attrs: mustprogress nocallback nofree nosync nounwind willreturn
declare void @llvm.va_end.p0(ptr) #3

; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: read)
define dso_local range(i32 -2147483647, -2147483648) i32 @deref(ptr noundef readonly captures(none) %0) local_unnamed_addr #4 !dbg !73 {
    #dbg_value(ptr %0, !78, !DIExpression(), !79)
  %2 = load i32, ptr %0, align 4, !dbg !80, !tbaa !64
  %3 = add nsw i32 %2, 1, !dbg !81
  ret i32 %3, !dbg !82
}

; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @clamp_add(i32 noundef %0, i32 noundef %1) local_unnamed_addr #0 !dbg !83 {
    #dbg_value(i32 %0, !87, !DIExpression(), !90)
    #dbg_value(i32 %1, !88, !DIExpression(), !90)
    #dbg_value(!DIArgList(i32 %0, i32 %1), !89, !DIExpression(DW_OP_LLVM_arg, 0, DW_OP_LLVM_convert, 32, DW_ATE_signed, DW_OP_LLVM_convert, 64, DW_ATE_signed, DW_OP_LLVM_arg, 1, DW_OP_LLVM_convert, 32, DW_ATE_signed, DW_OP_LLVM_convert, 64, DW_ATE_signed, DW_OP_plus, DW_OP_stack_value), !90)
  %3 = tail call i32 @llvm.sadd.sat.i32(i32 %0, i32 %1), !dbg !91
  ret i32 %3, !dbg !92
}

; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @mix(i32 noundef %0) local_unnamed_addr #0 !dbg !93 {
    #dbg_value(i32 %0, !99, !DIExpression(), !100)
  %2 = mul i32 %0, -1640531527, !dbg !101
  ret i32 %2, !dbg !102
}

; Function Attrs: nocallback nofree nosync nounwind speculatable willreturn memory(none)
declare i32 @llvm.sadd.sat.i32(i32, i32) #5

attributes #0 = { mustprogress nofree norecurse nosync nounwind willreturn memory(none) "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="generic-rv32" "target-features"="+32bit,+m,+relax,+zmmul,-a,-b,-c,-d,-e,-experimental-p,-experimental-smctr,-experimental-ssctr,-experimental-svukte,-experimental-xqccmp,-experimental-xqcia,-experimental-xqciac,-experimental-xqcibi,-experimental-xqcibm,-experimental-xqcicli,-experimental-xqcicm,-experimental-xqcics,-experimental-xqcicsr,-experimental-xqciint,-experimental-xqciio,-experimental-xqcilb,-experimental-xqcili,-experimental-xqcilia,-experimental-xqcilo,-experimental-xqcilsm,-experimental-xqcisim,-experimental-xqcisls,-experimental-xqcisync,-experimental-xrivosvisni,-experimental-xrivosvizip,-experimental-xsfmclic,-experimental-xsfsclic,-experimental-zalasr,-experimental-zicfilp,-experimental-zicfiss,-experimental-zvbc32e,-experimental-zvkgs,-experimental-zvqdotq,-f,-h,-q,-sdext,-sdtrig,-sha,-shcounterenw,-shgatpa,-shlcofideleg,-shtvala,-shvsatpa,-shvstvala,-shvstvecd,-smaia,-smcdeleg,-smcntrpmf,-smcsrind,-smdbltrp,-smepmp,-smmpm,-smnpm,-smrnmi,-smstateen,-ssaia,-ssccfg,-ssccptr,-sscofpmf,-sscounterenw,-sscsrind,-ssdbltrp,-ssnpm,-sspm,-ssqosid,-ssstateen,-ssstrict,-sstc,-sstvala,-sstvecd,-ssu64xl,-supm,-svade,-svadu,-svbare,-svinval,-svnapot,-svpbmt,-svvptc,-v,-xandesbfhcvt,-xandesperf,-xandesvbfhcvt,-xandesvdot,-xandesvpackfph,-xandesvsintload,-xcvalu,-xcvbi,-xcvbitmanip,-xcvelw,-xcvmac,-xcvmem,-xcvsimd,-xmipscbop,-xmipscmov,-xmipslsp,-xsfcease,-xsfmm128t,-xsfmm16t,-xsfmm32a16f,-xsfmm32a32f,-xsfmm32a8f,-xsfmm32a8i,-xsfmm32t,-xsfmm64a64f,-xsfmm64t,-xsfmmbase,-xsfvcp,-xsfvfnrclipxfqf,-xsfvfwmaccqqq,-xsfvqmaccdod,-xsfvqmaccqoq,-xsifivecdiscarddlone,-xsifivecflushdlone,-xtheadba,-xtheadbb,-xtheadbs,-xtheadcmo,-xtheadcondmov,-xtheadfmemidx,-xtheadmac,-xtheadmemidx,-xtheadmempair,-xtheadsync,-xtheadvdot,-xventanacondops,-xwchc,-za128rs,-za64rs,-zaamo,-zabha,-zacas,-zalrsc,-zama16b,-zawrs,-zba,-zbb,-zbc,-zbkb,-zbkc,-zbkx,-zbs,-zca,-zcb,-zcd,-zce,-zcf,-zclsd,-zcmop,-zcmp,-zcmt,-zdinx,-zfa,-zfbfmin,-zfh,-zfhmin,-zfinx,-zhinx,-zhinxmin,-zic64b,-zicbom,-zicbop,-zicboz,-ziccamoa,-ziccamoc,-ziccif,-zicclsm,-ziccrse,-zicntr,-zicond,-zicsr,-zifencei,-zihintntl,-zihintpause,-zihpm,-zilsd,-zimop,-zk,-zkn,-zknd,-zkne,-zknh,-zkr,-zks,-zksed,-zksh,-zkt,-ztso,-zvbb,-zvbc,-zve32f,-zve32x,-zve64d,-zve64f,-zve64x,-zvfbfmin,-zvfbfwma,-zvfh,-zvfhmin,-zvkb,-zvkg,-zvkn,-zvknc,-zvkned,-zvkng,-zvknha,-zvknhb,-zvks,-zvksc,-zvksed,-zvksg,-zvksh,-zvkt,-zvl1024b,-zvl128b,-zvl16384b,-zvl2048b,-zvl256b,-zvl32768b,-zvl32b,-zvl4096b,-zvl512b,-zvl64b,-zvl65536b,-zvl8192b" }
attributes #1 = { nofree norecurse nosync nounwind "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="generic-rv32" "target-features"="+32bit,+m,+relax,+zmmul,-a,-b,-c,-d,-e,-experimental-p,-experimental-smctr,-experimental-ssctr,-experimental-svukte,-experimental-xqccmp,-experimental-xqcia,-experimental-xqciac,-experimental-xqcibi,-experimental-xqcibm,-experimental-xqcicli,-experimental-xqcicm,-experimental-xqcics,-experimental-xqcicsr,-experimental-xqciint,-experimental-xqciio,-experimental-xqcilb,-experimental-xqcili,-experimental-xqcilia,-experimental-xqcilo,-experimental-xqcilsm,-experimental-xqcisim,-experimental-xqcisls,-experimental-xqcisync,-experimental-xrivosvisni,-experimental-xrivosvizip,-experimental-xsfmclic,-experimental-xsfsclic,-experimental-zalasr,-experimental-zicfilp,-experimental-zicfiss,-experimental-zvbc32e,-experimental-zvkgs,-experimental-zvqdotq,-f,-h,-q,-sdext,-sdtrig,-sha,-shcounterenw,-shgatpa,-shlcofideleg,-shtvala,-shvsatpa,-shvstvala,-shvstvecd,-smaia,-smcdeleg,-smcntrpmf,-smcsrind,-smdbltrp,-smepmp,-smmpm,-smnpm,-smrnmi,-smstateen,-ssaia,-ssccfg,-ssccptr,-sscofpmf,-sscounterenw,-sscsrind,-ssdbltrp,-ssnpm,-sspm,-ssqosid,-ssstateen,-ssstrict,-sstc,-sstvala,-sstvecd,-ssu64xl,-supm,-svade,-svadu,-svbare,-svinval,-svnapot,-svpbmt,-svvptc,-v,-xandesbfhcvt,-xandesperf,-xandesvbfhcvt,-xandesvdot,-xandesvpackfph,-xandesvsintload,-xcvalu,-xcvbi,-xcvbitmanip,-xcvelw,-xcvmac,-xcvmem,-xcvsimd,-xmipscbop,-xmipscmov,-xmipslsp,-xsfcease,-xsfmm128t,-xsfmm16t,-xsfmm32a16f,-xsfmm32a32f,-xsfmm32a8f,-xsfmm32a8i,-xsfmm32t,-xsfmm64a64f,-xsfmm64t,-xsfmmbase,-xsfvcp,-xsfvfnrclipxfqf,-xsfvfwmaccqqq,-xsfvqmaccdod,-xsfvqmaccqoq,-xsifivecdiscarddlone,-xsifivecflushdlone,-xtheadba,-xtheadbb,-xtheadbs,-xtheadcmo,-xtheadcondmov,-xtheadfmemidx,-xtheadmac,-xtheadmemidx,-xtheadmempair,-xtheadsync,-xtheadvdot,-xventanacondops,-xwchc,-za128rs,-za64rs,-zaamo,-zabha,-zacas,-zalrsc,-zama16b,-zawrs,-zba,-zbb,-zbc,-zbkb,-zbkc,-zbkx,-zbs,-zca,-zcb,-zcd,-zce,-zcf,-zclsd,-zcmop,-zcmp,-zcmt,-zdinx,-zfa,-zfbfmin,-zfh,-zfhmin,-zfinx,-zhinx,-zhinxmin,-zic64b,-zicbom,-zicbop,-zicboz,-ziccamoa,-ziccamoc,-ziccif,-zicclsm,-ziccrse,-zicntr,-zicond,-zicsr,-zifencei,-zihintntl,-zihintpause,-zihpm,-zilsd,-zimop,-zk,-zkn,-zknd,-zkne,-zknh,-zkr,-zks,-zksed,-zksh,-zkt,-ztso,-zvbb,-zvbc,-zve32f,-zve32x,-zve64d,-zve64f,-zve64x,-zvfbfmin,-zvfbfwma,-zvfh,-zvfhmin,-zvkb,-zvkg,-zvkn,-zvknc,-zvkned,-zvkng,-zvknha,-zvknhb,-zvks,-zvksc,-zvksed,-zvksg,-zvksh,-zvkt,-zvl1024b,-zvl128b,-zvl16384b,-zvl2048b,-zvl256b,-zvl32768b,-zvl32b,-zvl4096b,-zvl512b,-zvl64b,-zvl65536b,-zvl8192b" }
attributes #2 = { mustprogress nocallback nofree nosync nounwind willreturn memory(argmem: readwrite) }
attributes #3 = { mustprogress nocallback nofree nosync nounwind willreturn }
attributes #4 = { mustprogress nofree norecurse nosync nounwind willreturn memory(argmem: read) "no-trapping-math"="true" "stack-protector-buffer-size"="8" "target-cpu"="generic-rv32" "target-features"="+32bit,+m,+relax,+zmmul,-a,-b,-c,-d,-e,-experimental-p,-experimental-smctr,-experimental-ssctr,-experimental-svukte,-experimental-xqccmp,-experimental-xqcia,-experimental-xqciac,-experimental-xqcibi,-experimental-xqcibm,-experimental-xqcicli,-experimental-xqcicm,-experimental-xqcics,-experimental-xqcicsr,-experimental-xqciint,-experimental-xqciio,-experimental-xqcilb,-experimental-xqcili,-experimental-xqcilia,-experimental-xqcilo,-experimental-xqcilsm,-experimental-xqcisim,-experimental-xqcisls,-experimental-xqcisync,-experimental-xrivosvisni,-experimental-xrivosvizip,-experimental-xsfmclic,-experimental-xsfsclic,-experimental-zalasr,-experimental-zicfilp,-experimental-zicfiss,-experimental-zvbc32e,-experimental-zvkgs,-experimental-zvqdotq,-f,-h,-q,-sdext,-sdtrig,-sha,-shcounterenw,-shgatpa,-shlcofideleg,-shtvala,-shvsatpa,-shvstvala,-shvstvecd,-smaia,-smcdeleg,-smcntrpmf,-smcsrind,-smdbltrp,-smepmp,-smmpm,-smnpm,-smrnmi,-smstateen,-ssaia,-ssccfg,-ssccptr,-sscofpmf,-sscounterenw,-sscsrind,-ssdbltrp,-ssnpm,-sspm,-ssqosid,-ssstateen,-ssstrict,-sstc,-sstvala,-sstvecd,-ssu64xl,-supm,-svade,-svadu,-svbare,-svinval,-svnapot,-svpbmt,-svvptc,-v,-xandesbfhcvt,-xandesperf,-xandesvbfhcvt,-xandesvdot,-xandesvpackfph,-xandesvsintload,-xcvalu,-xcvbi,-xcvbitmanip,-xcvelw,-xcvmac,-xcvmem,-xcvsimd,-xmipscbop,-xmipscmov,-xmipslsp,-xsfcease,-xsfmm128t,-xsfmm16t,-xsfmm32a16f,-xsfmm32a32f,-xsfmm32a8f,-xsfmm32a8i,-xsfmm32t,-xsfmm64a64f,-xsfmm64t,-xsfmmbase,-xsfvcp,-xsfvfnrclipxfqf,-xsfvfwmaccqqq,-xsfvqmaccdod,-xsfvqmaccqoq,-xsifivecdiscarddlone,-xsifivecflushdlone,-xtheadba,-xtheadbb,-xtheadbs,-xtheadcmo,-xtheadcondmov,-xtheadfmemidx,-xtheadmac,-xtheadmemidx,-xtheadmempair,-xtheadsync,-xtheadvdot,-xventanacondops,-xwchc,-za128rs,-za64rs,-zaamo,-zabha,-zacas,-zalrsc,-zama16b,-zawrs,-zba,-zbb,-zbc,-zbkb,-zbkc,-zbkx,-zbs,-zca,-zcb,-zcd,-zce,-zcf,-zclsd,-zcmop,-zcmp,-zcmt,-zdinx,-zfa,-zfbfmin,-zfh,-zfhmin,-zfinx,-zhinx,-zhinxmin,-zic64b,-zicbom,-zicbop,-zicboz,-ziccamoa,-ziccamoc,-ziccif,-zicclsm,-ziccrse,-zicntr,-zicond,-zicsr,-zifencei,-zihintntl,-zihintpause,-zihpm,-zilsd,-zimop,-zk,-zkn,-zknd,-zkne,-zknh,-zkr,-zks,-zksed,-zksh,-zkt,-ztso,-zvbb,-zvbc,-zve32f,-zve32x,-zve64d,-zve64f,-zve64x,-zvfbfmin,-zvfbfwma,-zvfh,-zvfhmin,-zvkb,-zvkg,-zvkn,-zvknc,-zvkned,-zvkng,-zvknha,-zvknhb,-zvks,-zvksc,-zvksed,-zvksg,-zvksh,-zvkt,-zvl1024b,-zvl128b,-zvl16384b,-zvl2048b,-zvl256b,-zvl32768b,-zvl32b,-zvl4096b,-zvl512b,-zvl64b,-zvl65536b,-zvl8192b" }
attributes #5 = { nocallback nofree nosync nounwind speculatable willreturn memory(none) }
attributes #6 = { nounwind }

!llvm.dbg.cu = !{!0}
!llvm.module.flags = !{!8, !9, !10, !11, !12, !14, !15}
!llvm.ident = !{!16}

!0 = distinct !DICompileUnit(language: DW_LANG_C99, file: !1, producer: "Ubuntu clang version 21.1.8 (6ubuntu1)", isOptimized: true, runtimeVersion: 0, emissionKind: FullDebug, retainedTypes: !2, splitDebugInlining: false, nameTableKind: None)
!1 = !DIFile(filename: "/home/logan/.t3/userdata/antigravity-tmp/ac0a3dfd6ddd/run-oNWEA3/tmp80vzsa0_/refused.c", directory: "/home/logan/Dev/recant", checksumkind: CSK_MD5, checksum: "7397136bbfcaca0ff6d7bdd63fd1e105")
!2 = !{!3, !4, !7}
!3 = !DIBasicType(name: "int", size: 32, encoding: DW_ATE_signed)
!4 = !DIDerivedType(tag: DW_TAG_typedef, name: "int64_t", file: !5, line: 100, baseType: !6)
!5 = !DIFile(filename: "/usr/lib/llvm-21/lib/clang/21/include/stdint.h", directory: "", checksumkind: CSK_MD5, checksum: "a47a6a6c7fcbc62776237de6abac9549")
!6 = !DIBasicType(name: "long long", size: 64, encoding: DW_ATE_signed)
!7 = !DIDerivedType(tag: DW_TAG_typedef, name: "int32_t", file: !5, line: 197, baseType: !3)
!8 = !{i32 7, !"Dwarf Version", i32 5}
!9 = !{i32 2, !"Debug Info Version", i32 3}
!10 = !{i32 1, !"wchar_size", i32 4}
!11 = !{i32 1, !"target-abi", !"ilp32"}
!12 = !{i32 6, !"riscv-isa", !13}
!13 = !{!"rv32i2p1_m2p0_zmmul1p0"}
!14 = !{i32 8, !"SmallDataLimit", i32 0}
!15 = !{i32 7, !"debug-info-assignment-tracking", i1 true}
!16 = !{!"Ubuntu clang version 21.1.8 (6ubuntu1)"}
!17 = distinct !DISubprogram(name: "fmul", scope: !18, file: !18, line: 3, type: !19, scopeLine: 3, flags: DIFlagPrototyped | DIFlagAllCallsDescribed, spFlags: DISPFlagDefinition | DISPFlagOptimized, unit: !0, retainedNodes: !22)
!18 = !DIFile(filename: ".t3/userdata/antigravity-tmp/ac0a3dfd6ddd/run-oNWEA3/tmp80vzsa0_/refused.c", directory: "/home/logan", checksumkind: CSK_MD5, checksum: "7397136bbfcaca0ff6d7bdd63fd1e105")
!19 = !DISubroutineType(types: !20)
!20 = !{!21, !21, !21}
!21 = !DIBasicType(name: "float", size: 32, encoding: DW_ATE_float)
!22 = !{!23, !24}
!23 = !DILocalVariable(name: "a", arg: 1, scope: !17, file: !18, line: 3, type: !21)
!24 = !DILocalVariable(name: "b", arg: 2, scope: !17, file: !18, line: 3, type: !21)
!25 = !DILocation(line: 0, scope: !17)
!26 = !DILocation(line: 3, column: 41, scope: !17)
!27 = !DILocation(line: 3, column: 32, scope: !17)
!28 = distinct !DISubprogram(name: "to_int", scope: !18, file: !18, line: 4, type: !29, scopeLine: 4, flags: DIFlagPrototyped | DIFlagAllCallsDescribed, spFlags: DISPFlagDefinition | DISPFlagOptimized, unit: !0, retainedNodes: !32)
!29 = !DISubroutineType(types: !30)
!30 = !{!3, !31}
!31 = !DIBasicType(name: "double", size: 64, encoding: DW_ATE_float)
!32 = !{!33}
!33 = !DILocalVariable(name: "x", arg: 1, scope: !28, file: !18, line: 4, type: !31)
!34 = !DILocation(line: 0, scope: !28)
!35 = !DILocation(line: 4, column: 39, scope: !28)
!36 = !DILocation(line: 4, column: 31, scope: !28)
!37 = !DILocation(line: 4, column: 24, scope: !28)
!38 = distinct !DISubprogram(name: "vsum", scope: !18, file: !18, line: 5, type: !39, scopeLine: 5, flags: DIFlagPrototyped | DIFlagAllCallsDescribed, spFlags: DISPFlagDefinition | DISPFlagOptimized, unit: !0, retainedNodes: !41)
!39 = !DISubroutineType(types: !40)
!40 = !{!3, !3, null}
!41 = !{!42, !43, !48, !49}
!42 = !DILocalVariable(name: "n", arg: 1, scope: !38, file: !18, line: 5, type: !3)
!43 = !DILocalVariable(name: "ap", scope: !38, file: !18, line: 6, type: !44)
!44 = !DIDerivedType(tag: DW_TAG_typedef, name: "va_list", file: !45, line: 12, baseType: !46)
!45 = !DIFile(filename: "/usr/lib/llvm-21/lib/clang/21/include/__stdarg_va_list.h", directory: "", checksumkind: CSK_MD5, checksum: "7bd78a282b99fcfe41a9e3c566d14f7d")
!46 = !DIDerivedType(tag: DW_TAG_typedef, name: "__builtin_va_list", file: !18, baseType: !47)
!47 = !DIDerivedType(tag: DW_TAG_pointer_type, baseType: null, size: 32)
!48 = !DILocalVariable(name: "s", scope: !38, file: !18, line: 6, type: !3)
!49 = !DILocalVariable(name: "i", scope: !50, file: !18, line: 7, type: !3)
!50 = distinct !DILexicalBlock(scope: !38, file: !18, line: 7, column: 3)
!51 = distinct !DIAssignID()
!52 = !DILocation(line: 0, scope: !38)
!53 = !DILocation(line: 6, column: 3, scope: !38)
!54 = !DILocation(line: 6, column: 15, scope: !38)
!55 = !DILocation(line: 0, scope: !50)
!56 = !DILocation(line: 7, column: 21, scope: !57)
!57 = distinct !DILexicalBlock(scope: !50, file: !18, line: 7, column: 3)
!58 = !DILocation(line: 7, column: 3, scope: !50)
!59 = !DILocation(line: 8, column: 3, scope: !38)
!60 = !DILocation(line: 9, column: 1, scope: !38)
!61 = !DILocation(line: 8, column: 15, scope: !38)
!62 = !DILocation(line: 7, column: 36, scope: !57)
!63 = distinct !DIAssignID()
!64 = !{!65, !65, i64 0}
!65 = !{!"int", !66, i64 0}
!66 = !{!"omnipotent char", !67, i64 0}
!67 = !{!"Simple C/C++ TBAA"}
!68 = !DILocation(line: 7, column: 33, scope: !57)
!69 = !DILocation(line: 7, column: 27, scope: !57)
!70 = distinct !{!70, !58, !71, !72}
!71 = !DILocation(line: 7, column: 36, scope: !50)
!72 = !{!"llvm.loop.unroll.disable"}
!73 = distinct !DISubprogram(name: "deref", scope: !18, file: !18, line: 10, type: !74, scopeLine: 10, flags: DIFlagPrototyped | DIFlagAllCallsDescribed, spFlags: DISPFlagDefinition | DISPFlagOptimized, unit: !0, retainedNodes: !77)
!74 = !DISubroutineType(types: !75)
!75 = !{!3, !76}
!76 = !DIDerivedType(tag: DW_TAG_pointer_type, baseType: !3, size: 32)
!77 = !{!78}
!78 = !DILocalVariable(name: "p", arg: 1, scope: !73, file: !18, line: 10, type: !76)
!79 = !DILocation(line: 0, scope: !73)
!80 = !DILocation(line: 10, column: 28, scope: !73)
!81 = !DILocation(line: 10, column: 31, scope: !73)
!82 = !DILocation(line: 10, column: 21, scope: !73)
!83 = distinct !DISubprogram(name: "clamp_add", scope: !18, file: !18, line: 11, type: !84, scopeLine: 11, flags: DIFlagPrototyped | DIFlagAllCallsDescribed, spFlags: DISPFlagDefinition | DISPFlagOptimized, unit: !0, retainedNodes: !86)
!84 = !DISubroutineType(types: !85)
!85 = !{!7, !7, !7}
!86 = !{!87, !88, !89}
!87 = !DILocalVariable(name: "a", arg: 1, scope: !83, file: !18, line: 11, type: !7)
!88 = !DILocalVariable(name: "b", arg: 2, scope: !83, file: !18, line: 11, type: !7)
!89 = !DILocalVariable(name: "s", scope: !83, file: !18, line: 12, type: !4)
!90 = !DILocation(line: 0, scope: !83)
!91 = !DILocation(line: 13, column: 10, scope: !83)
!92 = !DILocation(line: 13, column: 3, scope: !83)
!93 = distinct !DISubprogram(name: "mix", scope: !18, file: !18, line: 15, type: !94, scopeLine: 15, flags: DIFlagPrototyped | DIFlagAllCallsDescribed, spFlags: DISPFlagDefinition | DISPFlagOptimized, unit: !0, retainedNodes: !98)
!94 = !DISubroutineType(types: !95)
!95 = !{!96, !96}
!96 = !DIDerivedType(tag: DW_TAG_typedef, name: "uint32_t", file: !5, line: 202, baseType: !97)
!97 = !DIBasicType(name: "unsigned int", size: 32, encoding: DW_ATE_unsigned)
!98 = !{!99}
!99 = !DILocalVariable(name: "x", arg: 1, scope: !93, file: !18, line: 15, type: !96)
!100 = !DILocation(line: 0, scope: !93)
!101 = !DILocation(line: 15, column: 37, scope: !93)
!102 = !DILocation(line: 15, column: 28, scope: !93)
