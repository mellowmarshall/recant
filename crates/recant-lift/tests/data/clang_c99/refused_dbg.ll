; GENERATED from crates/recant-lift/tests/data/clang_c99/refused.c (sha256=a5f0c70efc260129d58fa970dc5bb96f9b1bc26fa6d2608f3e4ff057a7190a82, body_sha256=6115a571b8dcc1eeaa991d0beb6d69e2e29beb9efc4e422159ff562a2d0d4246, flags=--target=riscv32 -march=rv32im -g) by crates/recant-lift (recant-clang-ir); do not edit
; ModuleID = 'refused.c'
source_filename = "refused.c"
target datalayout = "e-m:e-p:32:32-i64:64-n32-S128"
target triple = "riscv32-unknown-unknown"

; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(none)
define dso_local noundef float @fmul(float noundef %0, float noundef %1) local_unnamed_addr #0 !dbg !17 {
    #dbg_value(float %0, !22, !DIExpression(), !24)
    #dbg_value(float %1, !23, !DIExpression(), !24)
  %3 = fmul float %0, %1, !dbg !25
  ret float %3, !dbg !26
}

; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(none)
define dso_local i32 @to_int(double noundef %0) local_unnamed_addr #0 !dbg !27 {
    #dbg_value(double %0, !32, !DIExpression(), !33)
  %2 = fmul double %0, 2.000000e+00, !dbg !34
  %3 = fptosi double %2 to i32, !dbg !35
  ret i32 %3, !dbg !36
}

; Function Attrs: nofree norecurse nosync nounwind
define dso_local i32 @vsum(i32 noundef %0, ...) local_unnamed_addr #1 !dbg !37 {
  %2 = alloca ptr, align 4, !DIAssignID !50
    #dbg_assign(i1 poison, !42, !DIExpression(), !50, ptr %2, !DIExpression(), !51)
    #dbg_value(i32 %0, !41, !DIExpression(), !51)
  call void @llvm.lifetime.start.p0(i64 4, ptr nonnull %2) #6, !dbg !52
  call void @llvm.va_start.p0(ptr nonnull %2), !dbg !53
    #dbg_value(i32 0, !47, !DIExpression(), !51)
    #dbg_value(i32 0, !48, !DIExpression(), !54)
    #dbg_value(i32 0, !48, !DIExpression(), !54)
    #dbg_value(i32 0, !47, !DIExpression(), !51)
  %3 = icmp sgt i32 %0, 0, !dbg !55
  br i1 %3, label %4, label %6, !dbg !57

4:                                                ; preds = %1
  %5 = load ptr, ptr %2, align 4
  br label %8, !dbg !57

6:                                                ; preds = %8, %1
  %7 = phi i32 [ 0, %1 ], [ %14, %8 ], !dbg !51
  call void @llvm.va_end.p0(ptr %2), !dbg !58
  call void @llvm.lifetime.end.p0(i64 4, ptr nonnull %2) #6, !dbg !59
  ret i32 %7, !dbg !60

8:                                                ; preds = %4, %8
  %9 = phi i32 [ %15, %8 ], [ 0, %4 ]
  %10 = phi i32 [ %14, %8 ], [ 0, %4 ]
  %11 = phi ptr [ %12, %8 ], [ %5, %4 ]
    #dbg_value(i32 %9, !48, !DIExpression(), !54)
    #dbg_value(i32 %10, !47, !DIExpression(), !51)
  %12 = getelementptr inbounds nuw i8, ptr %11, i32 4, !dbg !61
  store ptr %12, ptr %2, align 4, !dbg !61, !DIAssignID !62
    #dbg_assign(ptr %12, !42, !DIExpression(), !62, ptr %2, !DIExpression(), !51)
  %13 = load i32, ptr %11, align 4, !dbg !61, !tbaa !63
  %14 = add nsw i32 %13, %10, !dbg !67
    #dbg_value(i32 %14, !47, !DIExpression(), !51)
  %15 = add nuw nsw i32 %9, 1, !dbg !68
    #dbg_value(i32 %15, !48, !DIExpression(), !54)
  %16 = icmp eq i32 %15, %0, !dbg !55
  br i1 %16, label %6, label %8, !dbg !57, !llvm.loop !69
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
define dso_local range(i32 -2147483647, -2147483648) i32 @deref(ptr noundef readonly captures(none) %0) local_unnamed_addr #4 !dbg !72 {
    #dbg_value(ptr %0, !77, !DIExpression(), !78)
  %2 = load i32, ptr %0, align 4, !dbg !79, !tbaa !63
  %3 = add nsw i32 %2, 1, !dbg !80
  ret i32 %3, !dbg !81
}

; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @clamp_add(i32 noundef %0, i32 noundef %1) local_unnamed_addr #0 !dbg !82 {
    #dbg_value(i32 %0, !86, !DIExpression(), !89)
    #dbg_value(i32 %1, !87, !DIExpression(), !89)
    #dbg_value(!DIArgList(i32 %0, i32 %1), !88, !DIExpression(DW_OP_LLVM_arg, 0, DW_OP_LLVM_convert, 32, DW_ATE_signed, DW_OP_LLVM_convert, 64, DW_ATE_signed, DW_OP_LLVM_arg, 1, DW_OP_LLVM_convert, 32, DW_ATE_signed, DW_OP_LLVM_convert, 64, DW_ATE_signed, DW_OP_plus, DW_OP_stack_value), !89)
  %3 = tail call i32 @llvm.sadd.sat.i32(i32 %0, i32 %1), !dbg !90
  ret i32 %3, !dbg !91
}

; Function Attrs: mustprogress nofree norecurse nosync nounwind willreturn memory(none)
define dso_local noundef i32 @mix(i32 noundef %0) local_unnamed_addr #0 !dbg !92 {
    #dbg_value(i32 %0, !98, !DIExpression(), !99)
  %2 = mul i32 %0, -1640531527, !dbg !100
  ret i32 %2, !dbg !101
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
!1 = !DIFile(filename: "refused.c", directory: ".", checksumkind: CSK_MD5, checksum: "7397136bbfcaca0ff6d7bdd63fd1e105")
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
!17 = distinct !DISubprogram(name: "fmul", scope: !1, file: !1, line: 3, type: !18, scopeLine: 3, flags: DIFlagPrototyped | DIFlagAllCallsDescribed, spFlags: DISPFlagDefinition | DISPFlagOptimized, unit: !0, retainedNodes: !21)
!18 = !DISubroutineType(types: !19)
!19 = !{!20, !20, !20}
!20 = !DIBasicType(name: "float", size: 32, encoding: DW_ATE_float)
!21 = !{!22, !23}
!22 = !DILocalVariable(name: "a", arg: 1, scope: !17, file: !1, line: 3, type: !20)
!23 = !DILocalVariable(name: "b", arg: 2, scope: !17, file: !1, line: 3, type: !20)
!24 = !DILocation(line: 0, scope: !17)
!25 = !DILocation(line: 3, column: 41, scope: !17)
!26 = !DILocation(line: 3, column: 32, scope: !17)
!27 = distinct !DISubprogram(name: "to_int", scope: !1, file: !1, line: 4, type: !28, scopeLine: 4, flags: DIFlagPrototyped | DIFlagAllCallsDescribed, spFlags: DISPFlagDefinition | DISPFlagOptimized, unit: !0, retainedNodes: !31)
!28 = !DISubroutineType(types: !29)
!29 = !{!3, !30}
!30 = !DIBasicType(name: "double", size: 64, encoding: DW_ATE_float)
!31 = !{!32}
!32 = !DILocalVariable(name: "x", arg: 1, scope: !27, file: !1, line: 4, type: !30)
!33 = !DILocation(line: 0, scope: !27)
!34 = !DILocation(line: 4, column: 39, scope: !27)
!35 = !DILocation(line: 4, column: 31, scope: !27)
!36 = !DILocation(line: 4, column: 24, scope: !27)
!37 = distinct !DISubprogram(name: "vsum", scope: !1, file: !1, line: 5, type: !38, scopeLine: 5, flags: DIFlagPrototyped | DIFlagAllCallsDescribed, spFlags: DISPFlagDefinition | DISPFlagOptimized, unit: !0, retainedNodes: !40)
!38 = !DISubroutineType(types: !39)
!39 = !{!3, !3, null}
!40 = !{!41, !42, !47, !48}
!41 = !DILocalVariable(name: "n", arg: 1, scope: !37, file: !1, line: 5, type: !3)
!42 = !DILocalVariable(name: "ap", scope: !37, file: !1, line: 6, type: !43)
!43 = !DIDerivedType(tag: DW_TAG_typedef, name: "va_list", file: !44, line: 12, baseType: !45)
!44 = !DIFile(filename: "/usr/lib/llvm-21/lib/clang/21/include/__stdarg_va_list.h", directory: "", checksumkind: CSK_MD5, checksum: "7bd78a282b99fcfe41a9e3c566d14f7d")
!45 = !DIDerivedType(tag: DW_TAG_typedef, name: "__builtin_va_list", file: !1, baseType: !46)
!46 = !DIDerivedType(tag: DW_TAG_pointer_type, baseType: null, size: 32)
!47 = !DILocalVariable(name: "s", scope: !37, file: !1, line: 6, type: !3)
!48 = !DILocalVariable(name: "i", scope: !49, file: !1, line: 7, type: !3)
!49 = distinct !DILexicalBlock(scope: !37, file: !1, line: 7, column: 3)
!50 = distinct !DIAssignID()
!51 = !DILocation(line: 0, scope: !37)
!52 = !DILocation(line: 6, column: 3, scope: !37)
!53 = !DILocation(line: 6, column: 15, scope: !37)
!54 = !DILocation(line: 0, scope: !49)
!55 = !DILocation(line: 7, column: 21, scope: !56)
!56 = distinct !DILexicalBlock(scope: !49, file: !1, line: 7, column: 3)
!57 = !DILocation(line: 7, column: 3, scope: !49)
!58 = !DILocation(line: 8, column: 3, scope: !37)
!59 = !DILocation(line: 9, column: 1, scope: !37)
!60 = !DILocation(line: 8, column: 15, scope: !37)
!61 = !DILocation(line: 7, column: 36, scope: !56)
!62 = distinct !DIAssignID()
!63 = !{!64, !64, i64 0}
!64 = !{!"int", !65, i64 0}
!65 = !{!"omnipotent char", !66, i64 0}
!66 = !{!"Simple C/C++ TBAA"}
!67 = !DILocation(line: 7, column: 33, scope: !56)
!68 = !DILocation(line: 7, column: 27, scope: !56)
!69 = distinct !{!69, !57, !70, !71}
!70 = !DILocation(line: 7, column: 36, scope: !49)
!71 = !{!"llvm.loop.unroll.disable"}
!72 = distinct !DISubprogram(name: "deref", scope: !1, file: !1, line: 10, type: !73, scopeLine: 10, flags: DIFlagPrototyped | DIFlagAllCallsDescribed, spFlags: DISPFlagDefinition | DISPFlagOptimized, unit: !0, retainedNodes: !76)
!73 = !DISubroutineType(types: !74)
!74 = !{!3, !75}
!75 = !DIDerivedType(tag: DW_TAG_pointer_type, baseType: !3, size: 32)
!76 = !{!77}
!77 = !DILocalVariable(name: "p", arg: 1, scope: !72, file: !1, line: 10, type: !75)
!78 = !DILocation(line: 0, scope: !72)
!79 = !DILocation(line: 10, column: 28, scope: !72)
!80 = !DILocation(line: 10, column: 31, scope: !72)
!81 = !DILocation(line: 10, column: 21, scope: !72)
!82 = distinct !DISubprogram(name: "clamp_add", scope: !1, file: !1, line: 11, type: !83, scopeLine: 11, flags: DIFlagPrototyped | DIFlagAllCallsDescribed, spFlags: DISPFlagDefinition | DISPFlagOptimized, unit: !0, retainedNodes: !85)
!83 = !DISubroutineType(types: !84)
!84 = !{!7, !7, !7}
!85 = !{!86, !87, !88}
!86 = !DILocalVariable(name: "a", arg: 1, scope: !82, file: !1, line: 11, type: !7)
!87 = !DILocalVariable(name: "b", arg: 2, scope: !82, file: !1, line: 11, type: !7)
!88 = !DILocalVariable(name: "s", scope: !82, file: !1, line: 12, type: !4)
!89 = !DILocation(line: 0, scope: !82)
!90 = !DILocation(line: 13, column: 10, scope: !82)
!91 = !DILocation(line: 13, column: 3, scope: !82)
!92 = distinct !DISubprogram(name: "mix", scope: !1, file: !1, line: 15, type: !93, scopeLine: 15, flags: DIFlagPrototyped | DIFlagAllCallsDescribed, spFlags: DISPFlagDefinition | DISPFlagOptimized, unit: !0, retainedNodes: !97)
!93 = !DISubroutineType(types: !94)
!94 = !{!95, !95}
!95 = !DIDerivedType(tag: DW_TAG_typedef, name: "uint32_t", file: !5, line: 202, baseType: !96)
!96 = !DIBasicType(name: "unsigned int", size: 32, encoding: DW_ATE_unsigned)
!97 = !{!98}
!98 = !DILocalVariable(name: "x", arg: 1, scope: !92, file: !1, line: 15, type: !95)
!99 = !DILocation(line: 0, scope: !92)
!100 = !DILocation(line: 15, column: 37, scope: !92)
!101 = !DILocation(line: 15, column: 28, scope: !92)
