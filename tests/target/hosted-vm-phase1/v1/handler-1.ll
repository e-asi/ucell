; ucell native stackless recursive MIR; frame is private and version-pinned
declare { i64, i1 } @llvm.sadd.with.overflow.i64(i64,i64)
declare { i64, i1 } @llvm.uadd.with.overflow.i64(i64,i64)
declare { i64, i1 } @llvm.ssub.with.overflow.i64(i64,i64)
declare { i64, i1 } @llvm.usub.with.overflow.i64(i64,i64)
declare { i64, i1 } @llvm.smul.with.overflow.i64(i64,i64)
declare { i64, i1 } @llvm.umul.with.overflow.i64(i64,i64)
define i32 @ucell_stackless___ucell_actor_Worker_Work(ptr %frame, ptr %fuel) {
entry:
  %magic_ptr = getelementptr i8, ptr %frame, i64 0
  %pc_ptr = getelementptr i8, ptr %frame, i64 8
  %pred_ptr = getelementptr i8, ptr %frame, i64 12
  %status_ptr = getelementptr i8, ptr %frame, i64 16
  %magic = load i64, ptr %magic_ptr, align 1
  %valid_magic = icmp eq i64 %magic, 3544424493902807893
  br i1 %valid_magic, label %header_status, label %invalid_frame
header_status:
  %status = load i32, ptr %status_ptr, align 1
  %ready = icmp ule i32 %status, 1
  br i1 %ready, label %dispatch, label %invalid_frame
dispatch:
  %pc = load i32, ptr %pc_ptr, align 1
  switch i32 %pc, label %invalid_frame [ i32 1, label %step1 i32 2, label %step2 i32 3, label %step3 i32 4, label %step4 i32 5, label %step5 i32 6, label %step6 i32 7, label %step7 i32 8, label %step8 i32 9, label %step9 i32 10, label %step10 i32 11, label %step11 i32 12, label %step12 i32 13, label %step13 i32 14, label %step14 i32 15, label %step15 i32 16, label %step16 i32 17, label %step17 i32 18, label %step18 i32 19, label %step19 i32 20, label %step20 i32 21, label %step21 i32 22, label %step22 i32 23, label %step23 i32 24, label %step24 i32 25, label %step25 i32 26, label %step26 i32 27, label %step27 i32 28, label %step28 i32 29, label %step29 i32 30, label %step30 i32 31, label %step31 i32 32, label %step32 i32 33, label %step33 i32 34, label %step34 i32 35, label %step35 i32 36, label %step36 i32 37, label %step37 i32 38, label %step38 i32 39, label %step39 i32 40, label %step40 i32 41, label %step41 i32 42, label %step42 i32 43, label %step43 i32 44, label %step44 i32 45, label %step45 i32 46, label %step46 i32 47, label %step47 i32 48, label %step48 i32 49, label %step49 i32 50, label %step50 i32 51, label %step51 i32 52, label %step52 ]
step1:
  %fuel1 = load i32, ptr %fuel, align 1
  %hasfuel1 = icmp ne i32 %fuel1, 0
  br i1 %hasfuel1, label %execute1, label %yield
execute1:
  %remaining1 = sub i32 %fuel1, 1
  store i32 %remaining1, ptr %fuel, align 1
  store i32 2, ptr %pc_ptr, align 1
  br label %dispatch
step2:
  %fuel2 = load i32, ptr %fuel, align 1
  %hasfuel2 = icmp ne i32 %fuel2, 0
  br i1 %hasfuel2, label %execute2, label %yield
execute2:
  %remaining2 = sub i32 %fuel2, 1
  store i32 %remaining2, ptr %fuel, align 1
  %step2_r3 = add i64 0, 0
  %save2_r3_ptr = getelementptr i8, ptr %frame, i64 120
  %save2_r3_byte0 = trunc i64 %step2_r3 to i8
  %save2_r3_p0 = getelementptr i8, ptr %save2_r3_ptr, i64 0
  store i8 %save2_r3_byte0, ptr %save2_r3_p0, align 1
  %save2_r3_shift1 = lshr i64 %step2_r3, 8
  %save2_r3_byte1 = trunc i64 %save2_r3_shift1 to i8
  %save2_r3_p1 = getelementptr i8, ptr %save2_r3_ptr, i64 1
  store i8 %save2_r3_byte1, ptr %save2_r3_p1, align 1
  %save2_r3_shift2 = lshr i64 %step2_r3, 16
  %save2_r3_byte2 = trunc i64 %save2_r3_shift2 to i8
  %save2_r3_p2 = getelementptr i8, ptr %save2_r3_ptr, i64 2
  store i8 %save2_r3_byte2, ptr %save2_r3_p2, align 1
  %save2_r3_shift3 = lshr i64 %step2_r3, 24
  %save2_r3_byte3 = trunc i64 %save2_r3_shift3 to i8
  %save2_r3_p3 = getelementptr i8, ptr %save2_r3_ptr, i64 3
  store i8 %save2_r3_byte3, ptr %save2_r3_p3, align 1
  %save2_r3_shift4 = lshr i64 %step2_r3, 32
  %save2_r3_byte4 = trunc i64 %save2_r3_shift4 to i8
  %save2_r3_p4 = getelementptr i8, ptr %save2_r3_ptr, i64 4
  store i8 %save2_r3_byte4, ptr %save2_r3_p4, align 1
  %save2_r3_shift5 = lshr i64 %step2_r3, 40
  %save2_r3_byte5 = trunc i64 %save2_r3_shift5 to i8
  %save2_r3_p5 = getelementptr i8, ptr %save2_r3_ptr, i64 5
  store i8 %save2_r3_byte5, ptr %save2_r3_p5, align 1
  %save2_r3_shift6 = lshr i64 %step2_r3, 48
  %save2_r3_byte6 = trunc i64 %save2_r3_shift6 to i8
  %save2_r3_p6 = getelementptr i8, ptr %save2_r3_ptr, i64 6
  store i8 %save2_r3_byte6, ptr %save2_r3_p6, align 1
  %save2_r3_shift7 = lshr i64 %step2_r3, 56
  %save2_r3_byte7 = trunc i64 %save2_r3_shift7 to i8
  %save2_r3_p7 = getelementptr i8, ptr %save2_r3_ptr, i64 7
  store i8 %save2_r3_byte7, ptr %save2_r3_p7, align 1
  store i32 3, ptr %pc_ptr, align 1
  br label %dispatch
step3:
  %fuel3 = load i32, ptr %fuel, align 1
  %hasfuel3 = icmp ne i32 %fuel3, 0
  br i1 %hasfuel3, label %execute3, label %yield
execute3:
  %remaining3 = sub i32 %fuel3, 1
  store i32 %remaining3, ptr %fuel, align 1
  %step3_r4 = add i64 0, 0
  %save3_r4_ptr = getelementptr i8, ptr %frame, i64 128
  %save3_r4_byte0 = trunc i64 %step3_r4 to i8
  %save3_r4_p0 = getelementptr i8, ptr %save3_r4_ptr, i64 0
  store i8 %save3_r4_byte0, ptr %save3_r4_p0, align 1
  %save3_r4_shift1 = lshr i64 %step3_r4, 8
  %save3_r4_byte1 = trunc i64 %save3_r4_shift1 to i8
  %save3_r4_p1 = getelementptr i8, ptr %save3_r4_ptr, i64 1
  store i8 %save3_r4_byte1, ptr %save3_r4_p1, align 1
  %save3_r4_shift2 = lshr i64 %step3_r4, 16
  %save3_r4_byte2 = trunc i64 %save3_r4_shift2 to i8
  %save3_r4_p2 = getelementptr i8, ptr %save3_r4_ptr, i64 2
  store i8 %save3_r4_byte2, ptr %save3_r4_p2, align 1
  %save3_r4_shift3 = lshr i64 %step3_r4, 24
  %save3_r4_byte3 = trunc i64 %save3_r4_shift3 to i8
  %save3_r4_p3 = getelementptr i8, ptr %save3_r4_ptr, i64 3
  store i8 %save3_r4_byte3, ptr %save3_r4_p3, align 1
  %save3_r4_shift4 = lshr i64 %step3_r4, 32
  %save3_r4_byte4 = trunc i64 %save3_r4_shift4 to i8
  %save3_r4_p4 = getelementptr i8, ptr %save3_r4_ptr, i64 4
  store i8 %save3_r4_byte4, ptr %save3_r4_p4, align 1
  %save3_r4_shift5 = lshr i64 %step3_r4, 40
  %save3_r4_byte5 = trunc i64 %save3_r4_shift5 to i8
  %save3_r4_p5 = getelementptr i8, ptr %save3_r4_ptr, i64 5
  store i8 %save3_r4_byte5, ptr %save3_r4_p5, align 1
  %save3_r4_shift6 = lshr i64 %step3_r4, 48
  %save3_r4_byte6 = trunc i64 %save3_r4_shift6 to i8
  %save3_r4_p6 = getelementptr i8, ptr %save3_r4_ptr, i64 6
  store i8 %save3_r4_byte6, ptr %save3_r4_p6, align 1
  %save3_r4_shift7 = lshr i64 %step3_r4, 56
  %save3_r4_byte7 = trunc i64 %save3_r4_shift7 to i8
  %save3_r4_p7 = getelementptr i8, ptr %save3_r4_ptr, i64 7
  store i8 %save3_r4_byte7, ptr %save3_r4_p7, align 1
  store i32 4, ptr %pc_ptr, align 1
  br label %dispatch
step4:
  %fuel4 = load i32, ptr %fuel, align 1
  %hasfuel4 = icmp ne i32 %fuel4, 0
  br i1 %hasfuel4, label %execute4, label %yield
execute4:
  %remaining4 = sub i32 %fuel4, 1
  store i32 %remaining4, ptr %fuel, align 1
  store i32 0, ptr %pred_ptr, align 1
  store i32 5, ptr %pc_ptr, align 1
  br label %dispatch
step5:
  %fuel5 = load i32, ptr %fuel, align 1
  %hasfuel5 = icmp ne i32 %fuel5, 0
  br i1 %hasfuel5, label %execute5, label %yield
execute5:
  %remaining5 = sub i32 %fuel5, 1
  store i32 %remaining5, ptr %fuel, align 1
  %pred5 = load i32, ptr %pred_ptr, align 1
  switch i32 %pred5, label %actor_failure [ i32 0, label %phi5_from0 i32 11, label %phi5_from11 ]
phi5_from0:
  %phi5_0_old5_ptr = getelementptr i8, ptr %frame, i64 96
  %phi5_0_old5_p0 = getelementptr i8, ptr %phi5_0_old5_ptr, i64 0
  %phi5_0_old5_raw0 = load i8, ptr %phi5_0_old5_p0, align 1
  %phi5_0_old5_wide0 = zext i8 %phi5_0_old5_raw0 to i64
  %phi5_0_old5_acc0 = or i64 0, %phi5_0_old5_wide0
  %phi5_0_old5_p1 = getelementptr i8, ptr %phi5_0_old5_ptr, i64 1
  %phi5_0_old5_raw1 = load i8, ptr %phi5_0_old5_p1, align 1
  %phi5_0_old5_wide1 = zext i8 %phi5_0_old5_raw1 to i64
  %phi5_0_old5_shift1 = shl i64 %phi5_0_old5_wide1, 8
  %phi5_0_old5_acc1 = or i64 %phi5_0_old5_acc0, %phi5_0_old5_shift1
  %phi5_0_old5_p2 = getelementptr i8, ptr %phi5_0_old5_ptr, i64 2
  %phi5_0_old5_raw2 = load i8, ptr %phi5_0_old5_p2, align 1
  %phi5_0_old5_wide2 = zext i8 %phi5_0_old5_raw2 to i64
  %phi5_0_old5_shift2 = shl i64 %phi5_0_old5_wide2, 16
  %phi5_0_old5_acc2 = or i64 %phi5_0_old5_acc1, %phi5_0_old5_shift2
  %phi5_0_old5_p3 = getelementptr i8, ptr %phi5_0_old5_ptr, i64 3
  %phi5_0_old5_raw3 = load i8, ptr %phi5_0_old5_p3, align 1
  %phi5_0_old5_wide3 = zext i8 %phi5_0_old5_raw3 to i64
  %phi5_0_old5_shift3 = shl i64 %phi5_0_old5_wide3, 24
  %phi5_0_old5_acc3 = or i64 %phi5_0_old5_acc2, %phi5_0_old5_shift3
  %phi5_0_old5_p4 = getelementptr i8, ptr %phi5_0_old5_ptr, i64 4
  %phi5_0_old5_raw4 = load i8, ptr %phi5_0_old5_p4, align 1
  %phi5_0_old5_wide4 = zext i8 %phi5_0_old5_raw4 to i64
  %phi5_0_old5_shift4 = shl i64 %phi5_0_old5_wide4, 32
  %phi5_0_old5_acc4 = or i64 %phi5_0_old5_acc3, %phi5_0_old5_shift4
  %phi5_0_old5_p5 = getelementptr i8, ptr %phi5_0_old5_ptr, i64 5
  %phi5_0_old5_raw5 = load i8, ptr %phi5_0_old5_p5, align 1
  %phi5_0_old5_wide5 = zext i8 %phi5_0_old5_raw5 to i64
  %phi5_0_old5_shift5 = shl i64 %phi5_0_old5_wide5, 40
  %phi5_0_old5_acc5 = or i64 %phi5_0_old5_acc4, %phi5_0_old5_shift5
  %phi5_0_old5_p6 = getelementptr i8, ptr %phi5_0_old5_ptr, i64 6
  %phi5_0_old5_raw6 = load i8, ptr %phi5_0_old5_p6, align 1
  %phi5_0_old5_wide6 = zext i8 %phi5_0_old5_raw6 to i64
  %phi5_0_old5_shift6 = shl i64 %phi5_0_old5_wide6, 48
  %phi5_0_old5_acc6 = or i64 %phi5_0_old5_acc5, %phi5_0_old5_shift6
  %phi5_0_old5_p7 = getelementptr i8, ptr %phi5_0_old5_ptr, i64 7
  %phi5_0_old5_raw7 = load i8, ptr %phi5_0_old5_p7, align 1
  %phi5_0_old5_wide7 = zext i8 %phi5_0_old5_raw7 to i64
  %phi5_0_old5_shift7 = shl i64 %phi5_0_old5_wide7, 56
  %phi5_0_old5 = or i64 %phi5_0_old5_acc6, %phi5_0_old5_shift7
  %phi5_0_old6_ptr = getelementptr i8, ptr %frame, i64 128
  %phi5_0_old6_p0 = getelementptr i8, ptr %phi5_0_old6_ptr, i64 0
  %phi5_0_old6_raw0 = load i8, ptr %phi5_0_old6_p0, align 1
  %phi5_0_old6_wide0 = zext i8 %phi5_0_old6_raw0 to i64
  %phi5_0_old6_acc0 = or i64 0, %phi5_0_old6_wide0
  %phi5_0_old6_p1 = getelementptr i8, ptr %phi5_0_old6_ptr, i64 1
  %phi5_0_old6_raw1 = load i8, ptr %phi5_0_old6_p1, align 1
  %phi5_0_old6_wide1 = zext i8 %phi5_0_old6_raw1 to i64
  %phi5_0_old6_shift1 = shl i64 %phi5_0_old6_wide1, 8
  %phi5_0_old6_acc1 = or i64 %phi5_0_old6_acc0, %phi5_0_old6_shift1
  %phi5_0_old6_p2 = getelementptr i8, ptr %phi5_0_old6_ptr, i64 2
  %phi5_0_old6_raw2 = load i8, ptr %phi5_0_old6_p2, align 1
  %phi5_0_old6_wide2 = zext i8 %phi5_0_old6_raw2 to i64
  %phi5_0_old6_shift2 = shl i64 %phi5_0_old6_wide2, 16
  %phi5_0_old6_acc2 = or i64 %phi5_0_old6_acc1, %phi5_0_old6_shift2
  %phi5_0_old6_p3 = getelementptr i8, ptr %phi5_0_old6_ptr, i64 3
  %phi5_0_old6_raw3 = load i8, ptr %phi5_0_old6_p3, align 1
  %phi5_0_old6_wide3 = zext i8 %phi5_0_old6_raw3 to i64
  %phi5_0_old6_shift3 = shl i64 %phi5_0_old6_wide3, 24
  %phi5_0_old6_acc3 = or i64 %phi5_0_old6_acc2, %phi5_0_old6_shift3
  %phi5_0_old6_p4 = getelementptr i8, ptr %phi5_0_old6_ptr, i64 4
  %phi5_0_old6_raw4 = load i8, ptr %phi5_0_old6_p4, align 1
  %phi5_0_old6_wide4 = zext i8 %phi5_0_old6_raw4 to i64
  %phi5_0_old6_shift4 = shl i64 %phi5_0_old6_wide4, 32
  %phi5_0_old6_acc4 = or i64 %phi5_0_old6_acc3, %phi5_0_old6_shift4
  %phi5_0_old6_p5 = getelementptr i8, ptr %phi5_0_old6_ptr, i64 5
  %phi5_0_old6_raw5 = load i8, ptr %phi5_0_old6_p5, align 1
  %phi5_0_old6_wide5 = zext i8 %phi5_0_old6_raw5 to i64
  %phi5_0_old6_shift5 = shl i64 %phi5_0_old6_wide5, 40
  %phi5_0_old6_acc5 = or i64 %phi5_0_old6_acc4, %phi5_0_old6_shift5
  %phi5_0_old6_p6 = getelementptr i8, ptr %phi5_0_old6_ptr, i64 6
  %phi5_0_old6_raw6 = load i8, ptr %phi5_0_old6_p6, align 1
  %phi5_0_old6_wide6 = zext i8 %phi5_0_old6_raw6 to i64
  %phi5_0_old6_shift6 = shl i64 %phi5_0_old6_wide6, 48
  %phi5_0_old6_acc6 = or i64 %phi5_0_old6_acc5, %phi5_0_old6_shift6
  %phi5_0_old6_p7 = getelementptr i8, ptr %phi5_0_old6_ptr, i64 7
  %phi5_0_old6_raw7 = load i8, ptr %phi5_0_old6_p7, align 1
  %phi5_0_old6_wide7 = zext i8 %phi5_0_old6_raw7 to i64
  %phi5_0_old6_shift7 = shl i64 %phi5_0_old6_wide7, 56
  %phi5_0_old6 = or i64 %phi5_0_old6_acc6, %phi5_0_old6_shift7
  %phi5_0_old7_ptr = getelementptr i8, ptr %frame, i64 104
  %phi5_0_old7_p0 = getelementptr i8, ptr %phi5_0_old7_ptr, i64 0
  %phi5_0_old7_raw0 = load i8, ptr %phi5_0_old7_p0, align 1
  %phi5_0_old7_wide0 = zext i8 %phi5_0_old7_raw0 to i64
  %phi5_0_old7_acc0 = or i64 0, %phi5_0_old7_wide0
  %phi5_0_old7_p1 = getelementptr i8, ptr %phi5_0_old7_ptr, i64 1
  %phi5_0_old7_raw1 = load i8, ptr %phi5_0_old7_p1, align 1
  %phi5_0_old7_wide1 = zext i8 %phi5_0_old7_raw1 to i64
  %phi5_0_old7_shift1 = shl i64 %phi5_0_old7_wide1, 8
  %phi5_0_old7_acc1 = or i64 %phi5_0_old7_acc0, %phi5_0_old7_shift1
  %phi5_0_old7_p2 = getelementptr i8, ptr %phi5_0_old7_ptr, i64 2
  %phi5_0_old7_raw2 = load i8, ptr %phi5_0_old7_p2, align 1
  %phi5_0_old7_wide2 = zext i8 %phi5_0_old7_raw2 to i64
  %phi5_0_old7_shift2 = shl i64 %phi5_0_old7_wide2, 16
  %phi5_0_old7_acc2 = or i64 %phi5_0_old7_acc1, %phi5_0_old7_shift2
  %phi5_0_old7_p3 = getelementptr i8, ptr %phi5_0_old7_ptr, i64 3
  %phi5_0_old7_raw3 = load i8, ptr %phi5_0_old7_p3, align 1
  %phi5_0_old7_wide3 = zext i8 %phi5_0_old7_raw3 to i64
  %phi5_0_old7_shift3 = shl i64 %phi5_0_old7_wide3, 24
  %phi5_0_old7_acc3 = or i64 %phi5_0_old7_acc2, %phi5_0_old7_shift3
  %phi5_0_old7_p4 = getelementptr i8, ptr %phi5_0_old7_ptr, i64 4
  %phi5_0_old7_raw4 = load i8, ptr %phi5_0_old7_p4, align 1
  %phi5_0_old7_wide4 = zext i8 %phi5_0_old7_raw4 to i64
  %phi5_0_old7_shift4 = shl i64 %phi5_0_old7_wide4, 32
  %phi5_0_old7_acc4 = or i64 %phi5_0_old7_acc3, %phi5_0_old7_shift4
  %phi5_0_old7_p5 = getelementptr i8, ptr %phi5_0_old7_ptr, i64 5
  %phi5_0_old7_raw5 = load i8, ptr %phi5_0_old7_p5, align 1
  %phi5_0_old7_wide5 = zext i8 %phi5_0_old7_raw5 to i64
  %phi5_0_old7_shift5 = shl i64 %phi5_0_old7_wide5, 40
  %phi5_0_old7_acc5 = or i64 %phi5_0_old7_acc4, %phi5_0_old7_shift5
  %phi5_0_old7_p6 = getelementptr i8, ptr %phi5_0_old7_ptr, i64 6
  %phi5_0_old7_raw6 = load i8, ptr %phi5_0_old7_p6, align 1
  %phi5_0_old7_wide6 = zext i8 %phi5_0_old7_raw6 to i64
  %phi5_0_old7_shift6 = shl i64 %phi5_0_old7_wide6, 48
  %phi5_0_old7_acc6 = or i64 %phi5_0_old7_acc5, %phi5_0_old7_shift6
  %phi5_0_old7_p7 = getelementptr i8, ptr %phi5_0_old7_ptr, i64 7
  %phi5_0_old7_raw7 = load i8, ptr %phi5_0_old7_p7, align 1
  %phi5_0_old7_wide7 = zext i8 %phi5_0_old7_raw7 to i64
  %phi5_0_old7_shift7 = shl i64 %phi5_0_old7_wide7, 56
  %phi5_0_old7 = or i64 %phi5_0_old7_acc6, %phi5_0_old7_shift7
  %phi5_0_old8_ptr = getelementptr i8, ptr %frame, i64 112
  %phi5_0_old8_p0 = getelementptr i8, ptr %phi5_0_old8_ptr, i64 0
  %phi5_0_old8_raw0 = load i8, ptr %phi5_0_old8_p0, align 1
  %phi5_0_old8_wide0 = zext i8 %phi5_0_old8_raw0 to i64
  %phi5_0_old8_acc0 = or i64 0, %phi5_0_old8_wide0
  %phi5_0_old8_p1 = getelementptr i8, ptr %phi5_0_old8_ptr, i64 1
  %phi5_0_old8_raw1 = load i8, ptr %phi5_0_old8_p1, align 1
  %phi5_0_old8_wide1 = zext i8 %phi5_0_old8_raw1 to i64
  %phi5_0_old8_shift1 = shl i64 %phi5_0_old8_wide1, 8
  %phi5_0_old8_acc1 = or i64 %phi5_0_old8_acc0, %phi5_0_old8_shift1
  %phi5_0_old8_p2 = getelementptr i8, ptr %phi5_0_old8_ptr, i64 2
  %phi5_0_old8_raw2 = load i8, ptr %phi5_0_old8_p2, align 1
  %phi5_0_old8_wide2 = zext i8 %phi5_0_old8_raw2 to i64
  %phi5_0_old8_shift2 = shl i64 %phi5_0_old8_wide2, 16
  %phi5_0_old8_acc2 = or i64 %phi5_0_old8_acc1, %phi5_0_old8_shift2
  %phi5_0_old8_p3 = getelementptr i8, ptr %phi5_0_old8_ptr, i64 3
  %phi5_0_old8_raw3 = load i8, ptr %phi5_0_old8_p3, align 1
  %phi5_0_old8_wide3 = zext i8 %phi5_0_old8_raw3 to i64
  %phi5_0_old8_shift3 = shl i64 %phi5_0_old8_wide3, 24
  %phi5_0_old8_acc3 = or i64 %phi5_0_old8_acc2, %phi5_0_old8_shift3
  %phi5_0_old8_p4 = getelementptr i8, ptr %phi5_0_old8_ptr, i64 4
  %phi5_0_old8_raw4 = load i8, ptr %phi5_0_old8_p4, align 1
  %phi5_0_old8_wide4 = zext i8 %phi5_0_old8_raw4 to i64
  %phi5_0_old8_shift4 = shl i64 %phi5_0_old8_wide4, 32
  %phi5_0_old8_acc4 = or i64 %phi5_0_old8_acc3, %phi5_0_old8_shift4
  %phi5_0_old8_p5 = getelementptr i8, ptr %phi5_0_old8_ptr, i64 5
  %phi5_0_old8_raw5 = load i8, ptr %phi5_0_old8_p5, align 1
  %phi5_0_old8_wide5 = zext i8 %phi5_0_old8_raw5 to i64
  %phi5_0_old8_shift5 = shl i64 %phi5_0_old8_wide5, 40
  %phi5_0_old8_acc5 = or i64 %phi5_0_old8_acc4, %phi5_0_old8_shift5
  %phi5_0_old8_p6 = getelementptr i8, ptr %phi5_0_old8_ptr, i64 6
  %phi5_0_old8_raw6 = load i8, ptr %phi5_0_old8_p6, align 1
  %phi5_0_old8_wide6 = zext i8 %phi5_0_old8_raw6 to i64
  %phi5_0_old8_shift6 = shl i64 %phi5_0_old8_wide6, 48
  %phi5_0_old8_acc6 = or i64 %phi5_0_old8_acc5, %phi5_0_old8_shift6
  %phi5_0_old8_p7 = getelementptr i8, ptr %phi5_0_old8_ptr, i64 7
  %phi5_0_old8_raw7 = load i8, ptr %phi5_0_old8_p7, align 1
  %phi5_0_old8_wide7 = zext i8 %phi5_0_old8_raw7 to i64
  %phi5_0_old8_shift7 = shl i64 %phi5_0_old8_wide7, 56
  %phi5_0_old8 = or i64 %phi5_0_old8_acc6, %phi5_0_old8_shift7
  %phi5_0_old9_ptr = getelementptr i8, ptr %frame, i64 120
  %phi5_0_old9_p0 = getelementptr i8, ptr %phi5_0_old9_ptr, i64 0
  %phi5_0_old9_raw0 = load i8, ptr %phi5_0_old9_p0, align 1
  %phi5_0_old9_wide0 = zext i8 %phi5_0_old9_raw0 to i64
  %phi5_0_old9_acc0 = or i64 0, %phi5_0_old9_wide0
  %phi5_0_old9_p1 = getelementptr i8, ptr %phi5_0_old9_ptr, i64 1
  %phi5_0_old9_raw1 = load i8, ptr %phi5_0_old9_p1, align 1
  %phi5_0_old9_wide1 = zext i8 %phi5_0_old9_raw1 to i64
  %phi5_0_old9_shift1 = shl i64 %phi5_0_old9_wide1, 8
  %phi5_0_old9_acc1 = or i64 %phi5_0_old9_acc0, %phi5_0_old9_shift1
  %phi5_0_old9_p2 = getelementptr i8, ptr %phi5_0_old9_ptr, i64 2
  %phi5_0_old9_raw2 = load i8, ptr %phi5_0_old9_p2, align 1
  %phi5_0_old9_wide2 = zext i8 %phi5_0_old9_raw2 to i64
  %phi5_0_old9_shift2 = shl i64 %phi5_0_old9_wide2, 16
  %phi5_0_old9_acc2 = or i64 %phi5_0_old9_acc1, %phi5_0_old9_shift2
  %phi5_0_old9_p3 = getelementptr i8, ptr %phi5_0_old9_ptr, i64 3
  %phi5_0_old9_raw3 = load i8, ptr %phi5_0_old9_p3, align 1
  %phi5_0_old9_wide3 = zext i8 %phi5_0_old9_raw3 to i64
  %phi5_0_old9_shift3 = shl i64 %phi5_0_old9_wide3, 24
  %phi5_0_old9_acc3 = or i64 %phi5_0_old9_acc2, %phi5_0_old9_shift3
  %phi5_0_old9_p4 = getelementptr i8, ptr %phi5_0_old9_ptr, i64 4
  %phi5_0_old9_raw4 = load i8, ptr %phi5_0_old9_p4, align 1
  %phi5_0_old9_wide4 = zext i8 %phi5_0_old9_raw4 to i64
  %phi5_0_old9_shift4 = shl i64 %phi5_0_old9_wide4, 32
  %phi5_0_old9_acc4 = or i64 %phi5_0_old9_acc3, %phi5_0_old9_shift4
  %phi5_0_old9_p5 = getelementptr i8, ptr %phi5_0_old9_ptr, i64 5
  %phi5_0_old9_raw5 = load i8, ptr %phi5_0_old9_p5, align 1
  %phi5_0_old9_wide5 = zext i8 %phi5_0_old9_raw5 to i64
  %phi5_0_old9_shift5 = shl i64 %phi5_0_old9_wide5, 40
  %phi5_0_old9_acc5 = or i64 %phi5_0_old9_acc4, %phi5_0_old9_shift5
  %phi5_0_old9_p6 = getelementptr i8, ptr %phi5_0_old9_ptr, i64 6
  %phi5_0_old9_raw6 = load i8, ptr %phi5_0_old9_p6, align 1
  %phi5_0_old9_wide6 = zext i8 %phi5_0_old9_raw6 to i64
  %phi5_0_old9_shift6 = shl i64 %phi5_0_old9_wide6, 48
  %phi5_0_old9_acc6 = or i64 %phi5_0_old9_acc5, %phi5_0_old9_shift6
  %phi5_0_old9_p7 = getelementptr i8, ptr %phi5_0_old9_ptr, i64 7
  %phi5_0_old9_raw7 = load i8, ptr %phi5_0_old9_p7, align 1
  %phi5_0_old9_wide7 = zext i8 %phi5_0_old9_raw7 to i64
  %phi5_0_old9_shift7 = shl i64 %phi5_0_old9_wide7, 56
  %phi5_0_old9 = or i64 %phi5_0_old9_acc6, %phi5_0_old9_shift7
  %phi5_0_old10_ptr = getelementptr i8, ptr %frame, i64 112
  %phi5_0_old10_p0 = getelementptr i8, ptr %phi5_0_old10_ptr, i64 0
  %phi5_0_old10_raw0 = load i8, ptr %phi5_0_old10_p0, align 1
  %phi5_0_old10_wide0 = zext i8 %phi5_0_old10_raw0 to i64
  %phi5_0_old10_acc0 = or i64 0, %phi5_0_old10_wide0
  %phi5_0_old10_p1 = getelementptr i8, ptr %phi5_0_old10_ptr, i64 1
  %phi5_0_old10_raw1 = load i8, ptr %phi5_0_old10_p1, align 1
  %phi5_0_old10_wide1 = zext i8 %phi5_0_old10_raw1 to i64
  %phi5_0_old10_shift1 = shl i64 %phi5_0_old10_wide1, 8
  %phi5_0_old10_acc1 = or i64 %phi5_0_old10_acc0, %phi5_0_old10_shift1
  %phi5_0_old10_p2 = getelementptr i8, ptr %phi5_0_old10_ptr, i64 2
  %phi5_0_old10_raw2 = load i8, ptr %phi5_0_old10_p2, align 1
  %phi5_0_old10_wide2 = zext i8 %phi5_0_old10_raw2 to i64
  %phi5_0_old10_shift2 = shl i64 %phi5_0_old10_wide2, 16
  %phi5_0_old10_acc2 = or i64 %phi5_0_old10_acc1, %phi5_0_old10_shift2
  %phi5_0_old10_p3 = getelementptr i8, ptr %phi5_0_old10_ptr, i64 3
  %phi5_0_old10_raw3 = load i8, ptr %phi5_0_old10_p3, align 1
  %phi5_0_old10_wide3 = zext i8 %phi5_0_old10_raw3 to i64
  %phi5_0_old10_shift3 = shl i64 %phi5_0_old10_wide3, 24
  %phi5_0_old10_acc3 = or i64 %phi5_0_old10_acc2, %phi5_0_old10_shift3
  %phi5_0_old10_p4 = getelementptr i8, ptr %phi5_0_old10_ptr, i64 4
  %phi5_0_old10_raw4 = load i8, ptr %phi5_0_old10_p4, align 1
  %phi5_0_old10_wide4 = zext i8 %phi5_0_old10_raw4 to i64
  %phi5_0_old10_shift4 = shl i64 %phi5_0_old10_wide4, 32
  %phi5_0_old10_acc4 = or i64 %phi5_0_old10_acc3, %phi5_0_old10_shift4
  %phi5_0_old10_p5 = getelementptr i8, ptr %phi5_0_old10_ptr, i64 5
  %phi5_0_old10_raw5 = load i8, ptr %phi5_0_old10_p5, align 1
  %phi5_0_old10_wide5 = zext i8 %phi5_0_old10_raw5 to i64
  %phi5_0_old10_shift5 = shl i64 %phi5_0_old10_wide5, 40
  %phi5_0_old10_acc5 = or i64 %phi5_0_old10_acc4, %phi5_0_old10_shift5
  %phi5_0_old10_p6 = getelementptr i8, ptr %phi5_0_old10_ptr, i64 6
  %phi5_0_old10_raw6 = load i8, ptr %phi5_0_old10_p6, align 1
  %phi5_0_old10_wide6 = zext i8 %phi5_0_old10_raw6 to i64
  %phi5_0_old10_shift6 = shl i64 %phi5_0_old10_wide6, 48
  %phi5_0_old10_acc6 = or i64 %phi5_0_old10_acc5, %phi5_0_old10_shift6
  %phi5_0_old10_p7 = getelementptr i8, ptr %phi5_0_old10_ptr, i64 7
  %phi5_0_old10_raw7 = load i8, ptr %phi5_0_old10_p7, align 1
  %phi5_0_old10_wide7 = zext i8 %phi5_0_old10_raw7 to i64
  %phi5_0_old10_shift7 = shl i64 %phi5_0_old10_wide7, 56
  %phi5_0_old10 = or i64 %phi5_0_old10_acc6, %phi5_0_old10_shift7
  %phi5_0_save5_ptr = getelementptr i8, ptr %frame, i64 136
  %phi5_0_save5_byte0 = trunc i64 %phi5_0_old5 to i8
  %phi5_0_save5_p0 = getelementptr i8, ptr %phi5_0_save5_ptr, i64 0
  store i8 %phi5_0_save5_byte0, ptr %phi5_0_save5_p0, align 1
  %phi5_0_save5_shift1 = lshr i64 %phi5_0_old5, 8
  %phi5_0_save5_byte1 = trunc i64 %phi5_0_save5_shift1 to i8
  %phi5_0_save5_p1 = getelementptr i8, ptr %phi5_0_save5_ptr, i64 1
  store i8 %phi5_0_save5_byte1, ptr %phi5_0_save5_p1, align 1
  %phi5_0_save5_shift2 = lshr i64 %phi5_0_old5, 16
  %phi5_0_save5_byte2 = trunc i64 %phi5_0_save5_shift2 to i8
  %phi5_0_save5_p2 = getelementptr i8, ptr %phi5_0_save5_ptr, i64 2
  store i8 %phi5_0_save5_byte2, ptr %phi5_0_save5_p2, align 1
  %phi5_0_save5_shift3 = lshr i64 %phi5_0_old5, 24
  %phi5_0_save5_byte3 = trunc i64 %phi5_0_save5_shift3 to i8
  %phi5_0_save5_p3 = getelementptr i8, ptr %phi5_0_save5_ptr, i64 3
  store i8 %phi5_0_save5_byte3, ptr %phi5_0_save5_p3, align 1
  %phi5_0_save5_shift4 = lshr i64 %phi5_0_old5, 32
  %phi5_0_save5_byte4 = trunc i64 %phi5_0_save5_shift4 to i8
  %phi5_0_save5_p4 = getelementptr i8, ptr %phi5_0_save5_ptr, i64 4
  store i8 %phi5_0_save5_byte4, ptr %phi5_0_save5_p4, align 1
  %phi5_0_save5_shift5 = lshr i64 %phi5_0_old5, 40
  %phi5_0_save5_byte5 = trunc i64 %phi5_0_save5_shift5 to i8
  %phi5_0_save5_p5 = getelementptr i8, ptr %phi5_0_save5_ptr, i64 5
  store i8 %phi5_0_save5_byte5, ptr %phi5_0_save5_p5, align 1
  %phi5_0_save5_shift6 = lshr i64 %phi5_0_old5, 48
  %phi5_0_save5_byte6 = trunc i64 %phi5_0_save5_shift6 to i8
  %phi5_0_save5_p6 = getelementptr i8, ptr %phi5_0_save5_ptr, i64 6
  store i8 %phi5_0_save5_byte6, ptr %phi5_0_save5_p6, align 1
  %phi5_0_save5_shift7 = lshr i64 %phi5_0_old5, 56
  %phi5_0_save5_byte7 = trunc i64 %phi5_0_save5_shift7 to i8
  %phi5_0_save5_p7 = getelementptr i8, ptr %phi5_0_save5_ptr, i64 7
  store i8 %phi5_0_save5_byte7, ptr %phi5_0_save5_p7, align 1
  %phi5_0_save6_ptr = getelementptr i8, ptr %frame, i64 144
  %phi5_0_save6_byte0 = trunc i64 %phi5_0_old6 to i8
  %phi5_0_save6_p0 = getelementptr i8, ptr %phi5_0_save6_ptr, i64 0
  store i8 %phi5_0_save6_byte0, ptr %phi5_0_save6_p0, align 1
  %phi5_0_save6_shift1 = lshr i64 %phi5_0_old6, 8
  %phi5_0_save6_byte1 = trunc i64 %phi5_0_save6_shift1 to i8
  %phi5_0_save6_p1 = getelementptr i8, ptr %phi5_0_save6_ptr, i64 1
  store i8 %phi5_0_save6_byte1, ptr %phi5_0_save6_p1, align 1
  %phi5_0_save6_shift2 = lshr i64 %phi5_0_old6, 16
  %phi5_0_save6_byte2 = trunc i64 %phi5_0_save6_shift2 to i8
  %phi5_0_save6_p2 = getelementptr i8, ptr %phi5_0_save6_ptr, i64 2
  store i8 %phi5_0_save6_byte2, ptr %phi5_0_save6_p2, align 1
  %phi5_0_save6_shift3 = lshr i64 %phi5_0_old6, 24
  %phi5_0_save6_byte3 = trunc i64 %phi5_0_save6_shift3 to i8
  %phi5_0_save6_p3 = getelementptr i8, ptr %phi5_0_save6_ptr, i64 3
  store i8 %phi5_0_save6_byte3, ptr %phi5_0_save6_p3, align 1
  %phi5_0_save6_shift4 = lshr i64 %phi5_0_old6, 32
  %phi5_0_save6_byte4 = trunc i64 %phi5_0_save6_shift4 to i8
  %phi5_0_save6_p4 = getelementptr i8, ptr %phi5_0_save6_ptr, i64 4
  store i8 %phi5_0_save6_byte4, ptr %phi5_0_save6_p4, align 1
  %phi5_0_save6_shift5 = lshr i64 %phi5_0_old6, 40
  %phi5_0_save6_byte5 = trunc i64 %phi5_0_save6_shift5 to i8
  %phi5_0_save6_p5 = getelementptr i8, ptr %phi5_0_save6_ptr, i64 5
  store i8 %phi5_0_save6_byte5, ptr %phi5_0_save6_p5, align 1
  %phi5_0_save6_shift6 = lshr i64 %phi5_0_old6, 48
  %phi5_0_save6_byte6 = trunc i64 %phi5_0_save6_shift6 to i8
  %phi5_0_save6_p6 = getelementptr i8, ptr %phi5_0_save6_ptr, i64 6
  store i8 %phi5_0_save6_byte6, ptr %phi5_0_save6_p6, align 1
  %phi5_0_save6_shift7 = lshr i64 %phi5_0_old6, 56
  %phi5_0_save6_byte7 = trunc i64 %phi5_0_save6_shift7 to i8
  %phi5_0_save6_p7 = getelementptr i8, ptr %phi5_0_save6_ptr, i64 7
  store i8 %phi5_0_save6_byte7, ptr %phi5_0_save6_p7, align 1
  %phi5_0_save7_ptr = getelementptr i8, ptr %frame, i64 152
  %phi5_0_save7_byte0 = trunc i64 %phi5_0_old7 to i8
  %phi5_0_save7_p0 = getelementptr i8, ptr %phi5_0_save7_ptr, i64 0
  store i8 %phi5_0_save7_byte0, ptr %phi5_0_save7_p0, align 1
  %phi5_0_save7_shift1 = lshr i64 %phi5_0_old7, 8
  %phi5_0_save7_byte1 = trunc i64 %phi5_0_save7_shift1 to i8
  %phi5_0_save7_p1 = getelementptr i8, ptr %phi5_0_save7_ptr, i64 1
  store i8 %phi5_0_save7_byte1, ptr %phi5_0_save7_p1, align 1
  %phi5_0_save7_shift2 = lshr i64 %phi5_0_old7, 16
  %phi5_0_save7_byte2 = trunc i64 %phi5_0_save7_shift2 to i8
  %phi5_0_save7_p2 = getelementptr i8, ptr %phi5_0_save7_ptr, i64 2
  store i8 %phi5_0_save7_byte2, ptr %phi5_0_save7_p2, align 1
  %phi5_0_save7_shift3 = lshr i64 %phi5_0_old7, 24
  %phi5_0_save7_byte3 = trunc i64 %phi5_0_save7_shift3 to i8
  %phi5_0_save7_p3 = getelementptr i8, ptr %phi5_0_save7_ptr, i64 3
  store i8 %phi5_0_save7_byte3, ptr %phi5_0_save7_p3, align 1
  %phi5_0_save7_shift4 = lshr i64 %phi5_0_old7, 32
  %phi5_0_save7_byte4 = trunc i64 %phi5_0_save7_shift4 to i8
  %phi5_0_save7_p4 = getelementptr i8, ptr %phi5_0_save7_ptr, i64 4
  store i8 %phi5_0_save7_byte4, ptr %phi5_0_save7_p4, align 1
  %phi5_0_save7_shift5 = lshr i64 %phi5_0_old7, 40
  %phi5_0_save7_byte5 = trunc i64 %phi5_0_save7_shift5 to i8
  %phi5_0_save7_p5 = getelementptr i8, ptr %phi5_0_save7_ptr, i64 5
  store i8 %phi5_0_save7_byte5, ptr %phi5_0_save7_p5, align 1
  %phi5_0_save7_shift6 = lshr i64 %phi5_0_old7, 48
  %phi5_0_save7_byte6 = trunc i64 %phi5_0_save7_shift6 to i8
  %phi5_0_save7_p6 = getelementptr i8, ptr %phi5_0_save7_ptr, i64 6
  store i8 %phi5_0_save7_byte6, ptr %phi5_0_save7_p6, align 1
  %phi5_0_save7_shift7 = lshr i64 %phi5_0_old7, 56
  %phi5_0_save7_byte7 = trunc i64 %phi5_0_save7_shift7 to i8
  %phi5_0_save7_p7 = getelementptr i8, ptr %phi5_0_save7_ptr, i64 7
  store i8 %phi5_0_save7_byte7, ptr %phi5_0_save7_p7, align 1
  %phi5_0_save8_ptr = getelementptr i8, ptr %frame, i64 160
  %phi5_0_save8_byte0 = trunc i64 %phi5_0_old8 to i8
  %phi5_0_save8_p0 = getelementptr i8, ptr %phi5_0_save8_ptr, i64 0
  store i8 %phi5_0_save8_byte0, ptr %phi5_0_save8_p0, align 1
  %phi5_0_save8_shift1 = lshr i64 %phi5_0_old8, 8
  %phi5_0_save8_byte1 = trunc i64 %phi5_0_save8_shift1 to i8
  %phi5_0_save8_p1 = getelementptr i8, ptr %phi5_0_save8_ptr, i64 1
  store i8 %phi5_0_save8_byte1, ptr %phi5_0_save8_p1, align 1
  %phi5_0_save8_shift2 = lshr i64 %phi5_0_old8, 16
  %phi5_0_save8_byte2 = trunc i64 %phi5_0_save8_shift2 to i8
  %phi5_0_save8_p2 = getelementptr i8, ptr %phi5_0_save8_ptr, i64 2
  store i8 %phi5_0_save8_byte2, ptr %phi5_0_save8_p2, align 1
  %phi5_0_save8_shift3 = lshr i64 %phi5_0_old8, 24
  %phi5_0_save8_byte3 = trunc i64 %phi5_0_save8_shift3 to i8
  %phi5_0_save8_p3 = getelementptr i8, ptr %phi5_0_save8_ptr, i64 3
  store i8 %phi5_0_save8_byte3, ptr %phi5_0_save8_p3, align 1
  %phi5_0_save8_shift4 = lshr i64 %phi5_0_old8, 32
  %phi5_0_save8_byte4 = trunc i64 %phi5_0_save8_shift4 to i8
  %phi5_0_save8_p4 = getelementptr i8, ptr %phi5_0_save8_ptr, i64 4
  store i8 %phi5_0_save8_byte4, ptr %phi5_0_save8_p4, align 1
  %phi5_0_save8_shift5 = lshr i64 %phi5_0_old8, 40
  %phi5_0_save8_byte5 = trunc i64 %phi5_0_save8_shift5 to i8
  %phi5_0_save8_p5 = getelementptr i8, ptr %phi5_0_save8_ptr, i64 5
  store i8 %phi5_0_save8_byte5, ptr %phi5_0_save8_p5, align 1
  %phi5_0_save8_shift6 = lshr i64 %phi5_0_old8, 48
  %phi5_0_save8_byte6 = trunc i64 %phi5_0_save8_shift6 to i8
  %phi5_0_save8_p6 = getelementptr i8, ptr %phi5_0_save8_ptr, i64 6
  store i8 %phi5_0_save8_byte6, ptr %phi5_0_save8_p6, align 1
  %phi5_0_save8_shift7 = lshr i64 %phi5_0_old8, 56
  %phi5_0_save8_byte7 = trunc i64 %phi5_0_save8_shift7 to i8
  %phi5_0_save8_p7 = getelementptr i8, ptr %phi5_0_save8_ptr, i64 7
  store i8 %phi5_0_save8_byte7, ptr %phi5_0_save8_p7, align 1
  %phi5_0_save9_ptr = getelementptr i8, ptr %frame, i64 168
  %phi5_0_save9_byte0 = trunc i64 %phi5_0_old9 to i8
  %phi5_0_save9_p0 = getelementptr i8, ptr %phi5_0_save9_ptr, i64 0
  store i8 %phi5_0_save9_byte0, ptr %phi5_0_save9_p0, align 1
  %phi5_0_save9_shift1 = lshr i64 %phi5_0_old9, 8
  %phi5_0_save9_byte1 = trunc i64 %phi5_0_save9_shift1 to i8
  %phi5_0_save9_p1 = getelementptr i8, ptr %phi5_0_save9_ptr, i64 1
  store i8 %phi5_0_save9_byte1, ptr %phi5_0_save9_p1, align 1
  %phi5_0_save9_shift2 = lshr i64 %phi5_0_old9, 16
  %phi5_0_save9_byte2 = trunc i64 %phi5_0_save9_shift2 to i8
  %phi5_0_save9_p2 = getelementptr i8, ptr %phi5_0_save9_ptr, i64 2
  store i8 %phi5_0_save9_byte2, ptr %phi5_0_save9_p2, align 1
  %phi5_0_save9_shift3 = lshr i64 %phi5_0_old9, 24
  %phi5_0_save9_byte3 = trunc i64 %phi5_0_save9_shift3 to i8
  %phi5_0_save9_p3 = getelementptr i8, ptr %phi5_0_save9_ptr, i64 3
  store i8 %phi5_0_save9_byte3, ptr %phi5_0_save9_p3, align 1
  %phi5_0_save9_shift4 = lshr i64 %phi5_0_old9, 32
  %phi5_0_save9_byte4 = trunc i64 %phi5_0_save9_shift4 to i8
  %phi5_0_save9_p4 = getelementptr i8, ptr %phi5_0_save9_ptr, i64 4
  store i8 %phi5_0_save9_byte4, ptr %phi5_0_save9_p4, align 1
  %phi5_0_save9_shift5 = lshr i64 %phi5_0_old9, 40
  %phi5_0_save9_byte5 = trunc i64 %phi5_0_save9_shift5 to i8
  %phi5_0_save9_p5 = getelementptr i8, ptr %phi5_0_save9_ptr, i64 5
  store i8 %phi5_0_save9_byte5, ptr %phi5_0_save9_p5, align 1
  %phi5_0_save9_shift6 = lshr i64 %phi5_0_old9, 48
  %phi5_0_save9_byte6 = trunc i64 %phi5_0_save9_shift6 to i8
  %phi5_0_save9_p6 = getelementptr i8, ptr %phi5_0_save9_ptr, i64 6
  store i8 %phi5_0_save9_byte6, ptr %phi5_0_save9_p6, align 1
  %phi5_0_save9_shift7 = lshr i64 %phi5_0_old9, 56
  %phi5_0_save9_byte7 = trunc i64 %phi5_0_save9_shift7 to i8
  %phi5_0_save9_p7 = getelementptr i8, ptr %phi5_0_save9_ptr, i64 7
  store i8 %phi5_0_save9_byte7, ptr %phi5_0_save9_p7, align 1
  %phi5_0_save10_ptr = getelementptr i8, ptr %frame, i64 176
  %phi5_0_save10_byte0 = trunc i64 %phi5_0_old10 to i8
  %phi5_0_save10_p0 = getelementptr i8, ptr %phi5_0_save10_ptr, i64 0
  store i8 %phi5_0_save10_byte0, ptr %phi5_0_save10_p0, align 1
  %phi5_0_save10_shift1 = lshr i64 %phi5_0_old10, 8
  %phi5_0_save10_byte1 = trunc i64 %phi5_0_save10_shift1 to i8
  %phi5_0_save10_p1 = getelementptr i8, ptr %phi5_0_save10_ptr, i64 1
  store i8 %phi5_0_save10_byte1, ptr %phi5_0_save10_p1, align 1
  %phi5_0_save10_shift2 = lshr i64 %phi5_0_old10, 16
  %phi5_0_save10_byte2 = trunc i64 %phi5_0_save10_shift2 to i8
  %phi5_0_save10_p2 = getelementptr i8, ptr %phi5_0_save10_ptr, i64 2
  store i8 %phi5_0_save10_byte2, ptr %phi5_0_save10_p2, align 1
  %phi5_0_save10_shift3 = lshr i64 %phi5_0_old10, 24
  %phi5_0_save10_byte3 = trunc i64 %phi5_0_save10_shift3 to i8
  %phi5_0_save10_p3 = getelementptr i8, ptr %phi5_0_save10_ptr, i64 3
  store i8 %phi5_0_save10_byte3, ptr %phi5_0_save10_p3, align 1
  %phi5_0_save10_shift4 = lshr i64 %phi5_0_old10, 32
  %phi5_0_save10_byte4 = trunc i64 %phi5_0_save10_shift4 to i8
  %phi5_0_save10_p4 = getelementptr i8, ptr %phi5_0_save10_ptr, i64 4
  store i8 %phi5_0_save10_byte4, ptr %phi5_0_save10_p4, align 1
  %phi5_0_save10_shift5 = lshr i64 %phi5_0_old10, 40
  %phi5_0_save10_byte5 = trunc i64 %phi5_0_save10_shift5 to i8
  %phi5_0_save10_p5 = getelementptr i8, ptr %phi5_0_save10_ptr, i64 5
  store i8 %phi5_0_save10_byte5, ptr %phi5_0_save10_p5, align 1
  %phi5_0_save10_shift6 = lshr i64 %phi5_0_old10, 48
  %phi5_0_save10_byte6 = trunc i64 %phi5_0_save10_shift6 to i8
  %phi5_0_save10_p6 = getelementptr i8, ptr %phi5_0_save10_ptr, i64 6
  store i8 %phi5_0_save10_byte6, ptr %phi5_0_save10_p6, align 1
  %phi5_0_save10_shift7 = lshr i64 %phi5_0_old10, 56
  %phi5_0_save10_byte7 = trunc i64 %phi5_0_save10_shift7 to i8
  %phi5_0_save10_p7 = getelementptr i8, ptr %phi5_0_save10_ptr, i64 7
  store i8 %phi5_0_save10_byte7, ptr %phi5_0_save10_p7, align 1
  store i32 6, ptr %pc_ptr, align 1
  br label %dispatch
phi5_from11:
  %phi5_11_old5_ptr = getelementptr i8, ptr %frame, i64 136
  %phi5_11_old5_p0 = getelementptr i8, ptr %phi5_11_old5_ptr, i64 0
  %phi5_11_old5_raw0 = load i8, ptr %phi5_11_old5_p0, align 1
  %phi5_11_old5_wide0 = zext i8 %phi5_11_old5_raw0 to i64
  %phi5_11_old5_acc0 = or i64 0, %phi5_11_old5_wide0
  %phi5_11_old5_p1 = getelementptr i8, ptr %phi5_11_old5_ptr, i64 1
  %phi5_11_old5_raw1 = load i8, ptr %phi5_11_old5_p1, align 1
  %phi5_11_old5_wide1 = zext i8 %phi5_11_old5_raw1 to i64
  %phi5_11_old5_shift1 = shl i64 %phi5_11_old5_wide1, 8
  %phi5_11_old5_acc1 = or i64 %phi5_11_old5_acc0, %phi5_11_old5_shift1
  %phi5_11_old5_p2 = getelementptr i8, ptr %phi5_11_old5_ptr, i64 2
  %phi5_11_old5_raw2 = load i8, ptr %phi5_11_old5_p2, align 1
  %phi5_11_old5_wide2 = zext i8 %phi5_11_old5_raw2 to i64
  %phi5_11_old5_shift2 = shl i64 %phi5_11_old5_wide2, 16
  %phi5_11_old5_acc2 = or i64 %phi5_11_old5_acc1, %phi5_11_old5_shift2
  %phi5_11_old5_p3 = getelementptr i8, ptr %phi5_11_old5_ptr, i64 3
  %phi5_11_old5_raw3 = load i8, ptr %phi5_11_old5_p3, align 1
  %phi5_11_old5_wide3 = zext i8 %phi5_11_old5_raw3 to i64
  %phi5_11_old5_shift3 = shl i64 %phi5_11_old5_wide3, 24
  %phi5_11_old5_acc3 = or i64 %phi5_11_old5_acc2, %phi5_11_old5_shift3
  %phi5_11_old5_p4 = getelementptr i8, ptr %phi5_11_old5_ptr, i64 4
  %phi5_11_old5_raw4 = load i8, ptr %phi5_11_old5_p4, align 1
  %phi5_11_old5_wide4 = zext i8 %phi5_11_old5_raw4 to i64
  %phi5_11_old5_shift4 = shl i64 %phi5_11_old5_wide4, 32
  %phi5_11_old5_acc4 = or i64 %phi5_11_old5_acc3, %phi5_11_old5_shift4
  %phi5_11_old5_p5 = getelementptr i8, ptr %phi5_11_old5_ptr, i64 5
  %phi5_11_old5_raw5 = load i8, ptr %phi5_11_old5_p5, align 1
  %phi5_11_old5_wide5 = zext i8 %phi5_11_old5_raw5 to i64
  %phi5_11_old5_shift5 = shl i64 %phi5_11_old5_wide5, 40
  %phi5_11_old5_acc5 = or i64 %phi5_11_old5_acc4, %phi5_11_old5_shift5
  %phi5_11_old5_p6 = getelementptr i8, ptr %phi5_11_old5_ptr, i64 6
  %phi5_11_old5_raw6 = load i8, ptr %phi5_11_old5_p6, align 1
  %phi5_11_old5_wide6 = zext i8 %phi5_11_old5_raw6 to i64
  %phi5_11_old5_shift6 = shl i64 %phi5_11_old5_wide6, 48
  %phi5_11_old5_acc6 = or i64 %phi5_11_old5_acc5, %phi5_11_old5_shift6
  %phi5_11_old5_p7 = getelementptr i8, ptr %phi5_11_old5_ptr, i64 7
  %phi5_11_old5_raw7 = load i8, ptr %phi5_11_old5_p7, align 1
  %phi5_11_old5_wide7 = zext i8 %phi5_11_old5_raw7 to i64
  %phi5_11_old5_shift7 = shl i64 %phi5_11_old5_wide7, 56
  %phi5_11_old5 = or i64 %phi5_11_old5_acc6, %phi5_11_old5_shift7
  %phi5_11_old6_ptr = getelementptr i8, ptr %frame, i64 348
  %phi5_11_old6_p0 = getelementptr i8, ptr %phi5_11_old6_ptr, i64 0
  %phi5_11_old6_raw0 = load i8, ptr %phi5_11_old6_p0, align 1
  %phi5_11_old6_wide0 = zext i8 %phi5_11_old6_raw0 to i64
  %phi5_11_old6_acc0 = or i64 0, %phi5_11_old6_wide0
  %phi5_11_old6_p1 = getelementptr i8, ptr %phi5_11_old6_ptr, i64 1
  %phi5_11_old6_raw1 = load i8, ptr %phi5_11_old6_p1, align 1
  %phi5_11_old6_wide1 = zext i8 %phi5_11_old6_raw1 to i64
  %phi5_11_old6_shift1 = shl i64 %phi5_11_old6_wide1, 8
  %phi5_11_old6_acc1 = or i64 %phi5_11_old6_acc0, %phi5_11_old6_shift1
  %phi5_11_old6_p2 = getelementptr i8, ptr %phi5_11_old6_ptr, i64 2
  %phi5_11_old6_raw2 = load i8, ptr %phi5_11_old6_p2, align 1
  %phi5_11_old6_wide2 = zext i8 %phi5_11_old6_raw2 to i64
  %phi5_11_old6_shift2 = shl i64 %phi5_11_old6_wide2, 16
  %phi5_11_old6_acc2 = or i64 %phi5_11_old6_acc1, %phi5_11_old6_shift2
  %phi5_11_old6_p3 = getelementptr i8, ptr %phi5_11_old6_ptr, i64 3
  %phi5_11_old6_raw3 = load i8, ptr %phi5_11_old6_p3, align 1
  %phi5_11_old6_wide3 = zext i8 %phi5_11_old6_raw3 to i64
  %phi5_11_old6_shift3 = shl i64 %phi5_11_old6_wide3, 24
  %phi5_11_old6_acc3 = or i64 %phi5_11_old6_acc2, %phi5_11_old6_shift3
  %phi5_11_old6_p4 = getelementptr i8, ptr %phi5_11_old6_ptr, i64 4
  %phi5_11_old6_raw4 = load i8, ptr %phi5_11_old6_p4, align 1
  %phi5_11_old6_wide4 = zext i8 %phi5_11_old6_raw4 to i64
  %phi5_11_old6_shift4 = shl i64 %phi5_11_old6_wide4, 32
  %phi5_11_old6_acc4 = or i64 %phi5_11_old6_acc3, %phi5_11_old6_shift4
  %phi5_11_old6_p5 = getelementptr i8, ptr %phi5_11_old6_ptr, i64 5
  %phi5_11_old6_raw5 = load i8, ptr %phi5_11_old6_p5, align 1
  %phi5_11_old6_wide5 = zext i8 %phi5_11_old6_raw5 to i64
  %phi5_11_old6_shift5 = shl i64 %phi5_11_old6_wide5, 40
  %phi5_11_old6_acc5 = or i64 %phi5_11_old6_acc4, %phi5_11_old6_shift5
  %phi5_11_old6_p6 = getelementptr i8, ptr %phi5_11_old6_ptr, i64 6
  %phi5_11_old6_raw6 = load i8, ptr %phi5_11_old6_p6, align 1
  %phi5_11_old6_wide6 = zext i8 %phi5_11_old6_raw6 to i64
  %phi5_11_old6_shift6 = shl i64 %phi5_11_old6_wide6, 48
  %phi5_11_old6_acc6 = or i64 %phi5_11_old6_acc5, %phi5_11_old6_shift6
  %phi5_11_old6_p7 = getelementptr i8, ptr %phi5_11_old6_ptr, i64 7
  %phi5_11_old6_raw7 = load i8, ptr %phi5_11_old6_p7, align 1
  %phi5_11_old6_wide7 = zext i8 %phi5_11_old6_raw7 to i64
  %phi5_11_old6_shift7 = shl i64 %phi5_11_old6_wide7, 56
  %phi5_11_old6 = or i64 %phi5_11_old6_acc6, %phi5_11_old6_shift7
  %phi5_11_old7_ptr = getelementptr i8, ptr %frame, i64 152
  %phi5_11_old7_p0 = getelementptr i8, ptr %phi5_11_old7_ptr, i64 0
  %phi5_11_old7_raw0 = load i8, ptr %phi5_11_old7_p0, align 1
  %phi5_11_old7_wide0 = zext i8 %phi5_11_old7_raw0 to i64
  %phi5_11_old7_acc0 = or i64 0, %phi5_11_old7_wide0
  %phi5_11_old7_p1 = getelementptr i8, ptr %phi5_11_old7_ptr, i64 1
  %phi5_11_old7_raw1 = load i8, ptr %phi5_11_old7_p1, align 1
  %phi5_11_old7_wide1 = zext i8 %phi5_11_old7_raw1 to i64
  %phi5_11_old7_shift1 = shl i64 %phi5_11_old7_wide1, 8
  %phi5_11_old7_acc1 = or i64 %phi5_11_old7_acc0, %phi5_11_old7_shift1
  %phi5_11_old7_p2 = getelementptr i8, ptr %phi5_11_old7_ptr, i64 2
  %phi5_11_old7_raw2 = load i8, ptr %phi5_11_old7_p2, align 1
  %phi5_11_old7_wide2 = zext i8 %phi5_11_old7_raw2 to i64
  %phi5_11_old7_shift2 = shl i64 %phi5_11_old7_wide2, 16
  %phi5_11_old7_acc2 = or i64 %phi5_11_old7_acc1, %phi5_11_old7_shift2
  %phi5_11_old7_p3 = getelementptr i8, ptr %phi5_11_old7_ptr, i64 3
  %phi5_11_old7_raw3 = load i8, ptr %phi5_11_old7_p3, align 1
  %phi5_11_old7_wide3 = zext i8 %phi5_11_old7_raw3 to i64
  %phi5_11_old7_shift3 = shl i64 %phi5_11_old7_wide3, 24
  %phi5_11_old7_acc3 = or i64 %phi5_11_old7_acc2, %phi5_11_old7_shift3
  %phi5_11_old7_p4 = getelementptr i8, ptr %phi5_11_old7_ptr, i64 4
  %phi5_11_old7_raw4 = load i8, ptr %phi5_11_old7_p4, align 1
  %phi5_11_old7_wide4 = zext i8 %phi5_11_old7_raw4 to i64
  %phi5_11_old7_shift4 = shl i64 %phi5_11_old7_wide4, 32
  %phi5_11_old7_acc4 = or i64 %phi5_11_old7_acc3, %phi5_11_old7_shift4
  %phi5_11_old7_p5 = getelementptr i8, ptr %phi5_11_old7_ptr, i64 5
  %phi5_11_old7_raw5 = load i8, ptr %phi5_11_old7_p5, align 1
  %phi5_11_old7_wide5 = zext i8 %phi5_11_old7_raw5 to i64
  %phi5_11_old7_shift5 = shl i64 %phi5_11_old7_wide5, 40
  %phi5_11_old7_acc5 = or i64 %phi5_11_old7_acc4, %phi5_11_old7_shift5
  %phi5_11_old7_p6 = getelementptr i8, ptr %phi5_11_old7_ptr, i64 6
  %phi5_11_old7_raw6 = load i8, ptr %phi5_11_old7_p6, align 1
  %phi5_11_old7_wide6 = zext i8 %phi5_11_old7_raw6 to i64
  %phi5_11_old7_shift6 = shl i64 %phi5_11_old7_wide6, 48
  %phi5_11_old7_acc6 = or i64 %phi5_11_old7_acc5, %phi5_11_old7_shift6
  %phi5_11_old7_p7 = getelementptr i8, ptr %phi5_11_old7_ptr, i64 7
  %phi5_11_old7_raw7 = load i8, ptr %phi5_11_old7_p7, align 1
  %phi5_11_old7_wide7 = zext i8 %phi5_11_old7_raw7 to i64
  %phi5_11_old7_shift7 = shl i64 %phi5_11_old7_wide7, 56
  %phi5_11_old7 = or i64 %phi5_11_old7_acc6, %phi5_11_old7_shift7
  %phi5_11_old8_ptr = getelementptr i8, ptr %frame, i64 160
  %phi5_11_old8_p0 = getelementptr i8, ptr %phi5_11_old8_ptr, i64 0
  %phi5_11_old8_raw0 = load i8, ptr %phi5_11_old8_p0, align 1
  %phi5_11_old8_wide0 = zext i8 %phi5_11_old8_raw0 to i64
  %phi5_11_old8_acc0 = or i64 0, %phi5_11_old8_wide0
  %phi5_11_old8_p1 = getelementptr i8, ptr %phi5_11_old8_ptr, i64 1
  %phi5_11_old8_raw1 = load i8, ptr %phi5_11_old8_p1, align 1
  %phi5_11_old8_wide1 = zext i8 %phi5_11_old8_raw1 to i64
  %phi5_11_old8_shift1 = shl i64 %phi5_11_old8_wide1, 8
  %phi5_11_old8_acc1 = or i64 %phi5_11_old8_acc0, %phi5_11_old8_shift1
  %phi5_11_old8_p2 = getelementptr i8, ptr %phi5_11_old8_ptr, i64 2
  %phi5_11_old8_raw2 = load i8, ptr %phi5_11_old8_p2, align 1
  %phi5_11_old8_wide2 = zext i8 %phi5_11_old8_raw2 to i64
  %phi5_11_old8_shift2 = shl i64 %phi5_11_old8_wide2, 16
  %phi5_11_old8_acc2 = or i64 %phi5_11_old8_acc1, %phi5_11_old8_shift2
  %phi5_11_old8_p3 = getelementptr i8, ptr %phi5_11_old8_ptr, i64 3
  %phi5_11_old8_raw3 = load i8, ptr %phi5_11_old8_p3, align 1
  %phi5_11_old8_wide3 = zext i8 %phi5_11_old8_raw3 to i64
  %phi5_11_old8_shift3 = shl i64 %phi5_11_old8_wide3, 24
  %phi5_11_old8_acc3 = or i64 %phi5_11_old8_acc2, %phi5_11_old8_shift3
  %phi5_11_old8_p4 = getelementptr i8, ptr %phi5_11_old8_ptr, i64 4
  %phi5_11_old8_raw4 = load i8, ptr %phi5_11_old8_p4, align 1
  %phi5_11_old8_wide4 = zext i8 %phi5_11_old8_raw4 to i64
  %phi5_11_old8_shift4 = shl i64 %phi5_11_old8_wide4, 32
  %phi5_11_old8_acc4 = or i64 %phi5_11_old8_acc3, %phi5_11_old8_shift4
  %phi5_11_old8_p5 = getelementptr i8, ptr %phi5_11_old8_ptr, i64 5
  %phi5_11_old8_raw5 = load i8, ptr %phi5_11_old8_p5, align 1
  %phi5_11_old8_wide5 = zext i8 %phi5_11_old8_raw5 to i64
  %phi5_11_old8_shift5 = shl i64 %phi5_11_old8_wide5, 40
  %phi5_11_old8_acc5 = or i64 %phi5_11_old8_acc4, %phi5_11_old8_shift5
  %phi5_11_old8_p6 = getelementptr i8, ptr %phi5_11_old8_ptr, i64 6
  %phi5_11_old8_raw6 = load i8, ptr %phi5_11_old8_p6, align 1
  %phi5_11_old8_wide6 = zext i8 %phi5_11_old8_raw6 to i64
  %phi5_11_old8_shift6 = shl i64 %phi5_11_old8_wide6, 48
  %phi5_11_old8_acc6 = or i64 %phi5_11_old8_acc5, %phi5_11_old8_shift6
  %phi5_11_old8_p7 = getelementptr i8, ptr %phi5_11_old8_ptr, i64 7
  %phi5_11_old8_raw7 = load i8, ptr %phi5_11_old8_p7, align 1
  %phi5_11_old8_wide7 = zext i8 %phi5_11_old8_raw7 to i64
  %phi5_11_old8_shift7 = shl i64 %phi5_11_old8_wide7, 56
  %phi5_11_old8 = or i64 %phi5_11_old8_acc6, %phi5_11_old8_shift7
  %phi5_11_old9_ptr = getelementptr i8, ptr %frame, i64 332
  %phi5_11_old9_p0 = getelementptr i8, ptr %phi5_11_old9_ptr, i64 0
  %phi5_11_old9_raw0 = load i8, ptr %phi5_11_old9_p0, align 1
  %phi5_11_old9_wide0 = zext i8 %phi5_11_old9_raw0 to i64
  %phi5_11_old9_acc0 = or i64 0, %phi5_11_old9_wide0
  %phi5_11_old9_p1 = getelementptr i8, ptr %phi5_11_old9_ptr, i64 1
  %phi5_11_old9_raw1 = load i8, ptr %phi5_11_old9_p1, align 1
  %phi5_11_old9_wide1 = zext i8 %phi5_11_old9_raw1 to i64
  %phi5_11_old9_shift1 = shl i64 %phi5_11_old9_wide1, 8
  %phi5_11_old9_acc1 = or i64 %phi5_11_old9_acc0, %phi5_11_old9_shift1
  %phi5_11_old9_p2 = getelementptr i8, ptr %phi5_11_old9_ptr, i64 2
  %phi5_11_old9_raw2 = load i8, ptr %phi5_11_old9_p2, align 1
  %phi5_11_old9_wide2 = zext i8 %phi5_11_old9_raw2 to i64
  %phi5_11_old9_shift2 = shl i64 %phi5_11_old9_wide2, 16
  %phi5_11_old9_acc2 = or i64 %phi5_11_old9_acc1, %phi5_11_old9_shift2
  %phi5_11_old9_p3 = getelementptr i8, ptr %phi5_11_old9_ptr, i64 3
  %phi5_11_old9_raw3 = load i8, ptr %phi5_11_old9_p3, align 1
  %phi5_11_old9_wide3 = zext i8 %phi5_11_old9_raw3 to i64
  %phi5_11_old9_shift3 = shl i64 %phi5_11_old9_wide3, 24
  %phi5_11_old9_acc3 = or i64 %phi5_11_old9_acc2, %phi5_11_old9_shift3
  %phi5_11_old9_p4 = getelementptr i8, ptr %phi5_11_old9_ptr, i64 4
  %phi5_11_old9_raw4 = load i8, ptr %phi5_11_old9_p4, align 1
  %phi5_11_old9_wide4 = zext i8 %phi5_11_old9_raw4 to i64
  %phi5_11_old9_shift4 = shl i64 %phi5_11_old9_wide4, 32
  %phi5_11_old9_acc4 = or i64 %phi5_11_old9_acc3, %phi5_11_old9_shift4
  %phi5_11_old9_p5 = getelementptr i8, ptr %phi5_11_old9_ptr, i64 5
  %phi5_11_old9_raw5 = load i8, ptr %phi5_11_old9_p5, align 1
  %phi5_11_old9_wide5 = zext i8 %phi5_11_old9_raw5 to i64
  %phi5_11_old9_shift5 = shl i64 %phi5_11_old9_wide5, 40
  %phi5_11_old9_acc5 = or i64 %phi5_11_old9_acc4, %phi5_11_old9_shift5
  %phi5_11_old9_p6 = getelementptr i8, ptr %phi5_11_old9_ptr, i64 6
  %phi5_11_old9_raw6 = load i8, ptr %phi5_11_old9_p6, align 1
  %phi5_11_old9_wide6 = zext i8 %phi5_11_old9_raw6 to i64
  %phi5_11_old9_shift6 = shl i64 %phi5_11_old9_wide6, 48
  %phi5_11_old9_acc6 = or i64 %phi5_11_old9_acc5, %phi5_11_old9_shift6
  %phi5_11_old9_p7 = getelementptr i8, ptr %phi5_11_old9_ptr, i64 7
  %phi5_11_old9_raw7 = load i8, ptr %phi5_11_old9_p7, align 1
  %phi5_11_old9_wide7 = zext i8 %phi5_11_old9_raw7 to i64
  %phi5_11_old9_shift7 = shl i64 %phi5_11_old9_wide7, 56
  %phi5_11_old9 = or i64 %phi5_11_old9_acc6, %phi5_11_old9_shift7
  %phi5_11_old10_ptr = getelementptr i8, ptr %frame, i64 225
  %phi5_11_old10_p0 = getelementptr i8, ptr %phi5_11_old10_ptr, i64 0
  %phi5_11_old10_raw0 = load i8, ptr %phi5_11_old10_p0, align 1
  %phi5_11_old10_wide0 = zext i8 %phi5_11_old10_raw0 to i64
  %phi5_11_old10_acc0 = or i64 0, %phi5_11_old10_wide0
  %phi5_11_old10_p1 = getelementptr i8, ptr %phi5_11_old10_ptr, i64 1
  %phi5_11_old10_raw1 = load i8, ptr %phi5_11_old10_p1, align 1
  %phi5_11_old10_wide1 = zext i8 %phi5_11_old10_raw1 to i64
  %phi5_11_old10_shift1 = shl i64 %phi5_11_old10_wide1, 8
  %phi5_11_old10_acc1 = or i64 %phi5_11_old10_acc0, %phi5_11_old10_shift1
  %phi5_11_old10_p2 = getelementptr i8, ptr %phi5_11_old10_ptr, i64 2
  %phi5_11_old10_raw2 = load i8, ptr %phi5_11_old10_p2, align 1
  %phi5_11_old10_wide2 = zext i8 %phi5_11_old10_raw2 to i64
  %phi5_11_old10_shift2 = shl i64 %phi5_11_old10_wide2, 16
  %phi5_11_old10_acc2 = or i64 %phi5_11_old10_acc1, %phi5_11_old10_shift2
  %phi5_11_old10_p3 = getelementptr i8, ptr %phi5_11_old10_ptr, i64 3
  %phi5_11_old10_raw3 = load i8, ptr %phi5_11_old10_p3, align 1
  %phi5_11_old10_wide3 = zext i8 %phi5_11_old10_raw3 to i64
  %phi5_11_old10_shift3 = shl i64 %phi5_11_old10_wide3, 24
  %phi5_11_old10_acc3 = or i64 %phi5_11_old10_acc2, %phi5_11_old10_shift3
  %phi5_11_old10_p4 = getelementptr i8, ptr %phi5_11_old10_ptr, i64 4
  %phi5_11_old10_raw4 = load i8, ptr %phi5_11_old10_p4, align 1
  %phi5_11_old10_wide4 = zext i8 %phi5_11_old10_raw4 to i64
  %phi5_11_old10_shift4 = shl i64 %phi5_11_old10_wide4, 32
  %phi5_11_old10_acc4 = or i64 %phi5_11_old10_acc3, %phi5_11_old10_shift4
  %phi5_11_old10_p5 = getelementptr i8, ptr %phi5_11_old10_ptr, i64 5
  %phi5_11_old10_raw5 = load i8, ptr %phi5_11_old10_p5, align 1
  %phi5_11_old10_wide5 = zext i8 %phi5_11_old10_raw5 to i64
  %phi5_11_old10_shift5 = shl i64 %phi5_11_old10_wide5, 40
  %phi5_11_old10_acc5 = or i64 %phi5_11_old10_acc4, %phi5_11_old10_shift5
  %phi5_11_old10_p6 = getelementptr i8, ptr %phi5_11_old10_ptr, i64 6
  %phi5_11_old10_raw6 = load i8, ptr %phi5_11_old10_p6, align 1
  %phi5_11_old10_wide6 = zext i8 %phi5_11_old10_raw6 to i64
  %phi5_11_old10_shift6 = shl i64 %phi5_11_old10_wide6, 48
  %phi5_11_old10_acc6 = or i64 %phi5_11_old10_acc5, %phi5_11_old10_shift6
  %phi5_11_old10_p7 = getelementptr i8, ptr %phi5_11_old10_ptr, i64 7
  %phi5_11_old10_raw7 = load i8, ptr %phi5_11_old10_p7, align 1
  %phi5_11_old10_wide7 = zext i8 %phi5_11_old10_raw7 to i64
  %phi5_11_old10_shift7 = shl i64 %phi5_11_old10_wide7, 56
  %phi5_11_old10 = or i64 %phi5_11_old10_acc6, %phi5_11_old10_shift7
  %phi5_11_save5_ptr = getelementptr i8, ptr %frame, i64 136
  %phi5_11_save5_byte0 = trunc i64 %phi5_11_old5 to i8
  %phi5_11_save5_p0 = getelementptr i8, ptr %phi5_11_save5_ptr, i64 0
  store i8 %phi5_11_save5_byte0, ptr %phi5_11_save5_p0, align 1
  %phi5_11_save5_shift1 = lshr i64 %phi5_11_old5, 8
  %phi5_11_save5_byte1 = trunc i64 %phi5_11_save5_shift1 to i8
  %phi5_11_save5_p1 = getelementptr i8, ptr %phi5_11_save5_ptr, i64 1
  store i8 %phi5_11_save5_byte1, ptr %phi5_11_save5_p1, align 1
  %phi5_11_save5_shift2 = lshr i64 %phi5_11_old5, 16
  %phi5_11_save5_byte2 = trunc i64 %phi5_11_save5_shift2 to i8
  %phi5_11_save5_p2 = getelementptr i8, ptr %phi5_11_save5_ptr, i64 2
  store i8 %phi5_11_save5_byte2, ptr %phi5_11_save5_p2, align 1
  %phi5_11_save5_shift3 = lshr i64 %phi5_11_old5, 24
  %phi5_11_save5_byte3 = trunc i64 %phi5_11_save5_shift3 to i8
  %phi5_11_save5_p3 = getelementptr i8, ptr %phi5_11_save5_ptr, i64 3
  store i8 %phi5_11_save5_byte3, ptr %phi5_11_save5_p3, align 1
  %phi5_11_save5_shift4 = lshr i64 %phi5_11_old5, 32
  %phi5_11_save5_byte4 = trunc i64 %phi5_11_save5_shift4 to i8
  %phi5_11_save5_p4 = getelementptr i8, ptr %phi5_11_save5_ptr, i64 4
  store i8 %phi5_11_save5_byte4, ptr %phi5_11_save5_p4, align 1
  %phi5_11_save5_shift5 = lshr i64 %phi5_11_old5, 40
  %phi5_11_save5_byte5 = trunc i64 %phi5_11_save5_shift5 to i8
  %phi5_11_save5_p5 = getelementptr i8, ptr %phi5_11_save5_ptr, i64 5
  store i8 %phi5_11_save5_byte5, ptr %phi5_11_save5_p5, align 1
  %phi5_11_save5_shift6 = lshr i64 %phi5_11_old5, 48
  %phi5_11_save5_byte6 = trunc i64 %phi5_11_save5_shift6 to i8
  %phi5_11_save5_p6 = getelementptr i8, ptr %phi5_11_save5_ptr, i64 6
  store i8 %phi5_11_save5_byte6, ptr %phi5_11_save5_p6, align 1
  %phi5_11_save5_shift7 = lshr i64 %phi5_11_old5, 56
  %phi5_11_save5_byte7 = trunc i64 %phi5_11_save5_shift7 to i8
  %phi5_11_save5_p7 = getelementptr i8, ptr %phi5_11_save5_ptr, i64 7
  store i8 %phi5_11_save5_byte7, ptr %phi5_11_save5_p7, align 1
  %phi5_11_save6_ptr = getelementptr i8, ptr %frame, i64 144
  %phi5_11_save6_byte0 = trunc i64 %phi5_11_old6 to i8
  %phi5_11_save6_p0 = getelementptr i8, ptr %phi5_11_save6_ptr, i64 0
  store i8 %phi5_11_save6_byte0, ptr %phi5_11_save6_p0, align 1
  %phi5_11_save6_shift1 = lshr i64 %phi5_11_old6, 8
  %phi5_11_save6_byte1 = trunc i64 %phi5_11_save6_shift1 to i8
  %phi5_11_save6_p1 = getelementptr i8, ptr %phi5_11_save6_ptr, i64 1
  store i8 %phi5_11_save6_byte1, ptr %phi5_11_save6_p1, align 1
  %phi5_11_save6_shift2 = lshr i64 %phi5_11_old6, 16
  %phi5_11_save6_byte2 = trunc i64 %phi5_11_save6_shift2 to i8
  %phi5_11_save6_p2 = getelementptr i8, ptr %phi5_11_save6_ptr, i64 2
  store i8 %phi5_11_save6_byte2, ptr %phi5_11_save6_p2, align 1
  %phi5_11_save6_shift3 = lshr i64 %phi5_11_old6, 24
  %phi5_11_save6_byte3 = trunc i64 %phi5_11_save6_shift3 to i8
  %phi5_11_save6_p3 = getelementptr i8, ptr %phi5_11_save6_ptr, i64 3
  store i8 %phi5_11_save6_byte3, ptr %phi5_11_save6_p3, align 1
  %phi5_11_save6_shift4 = lshr i64 %phi5_11_old6, 32
  %phi5_11_save6_byte4 = trunc i64 %phi5_11_save6_shift4 to i8
  %phi5_11_save6_p4 = getelementptr i8, ptr %phi5_11_save6_ptr, i64 4
  store i8 %phi5_11_save6_byte4, ptr %phi5_11_save6_p4, align 1
  %phi5_11_save6_shift5 = lshr i64 %phi5_11_old6, 40
  %phi5_11_save6_byte5 = trunc i64 %phi5_11_save6_shift5 to i8
  %phi5_11_save6_p5 = getelementptr i8, ptr %phi5_11_save6_ptr, i64 5
  store i8 %phi5_11_save6_byte5, ptr %phi5_11_save6_p5, align 1
  %phi5_11_save6_shift6 = lshr i64 %phi5_11_old6, 48
  %phi5_11_save6_byte6 = trunc i64 %phi5_11_save6_shift6 to i8
  %phi5_11_save6_p6 = getelementptr i8, ptr %phi5_11_save6_ptr, i64 6
  store i8 %phi5_11_save6_byte6, ptr %phi5_11_save6_p6, align 1
  %phi5_11_save6_shift7 = lshr i64 %phi5_11_old6, 56
  %phi5_11_save6_byte7 = trunc i64 %phi5_11_save6_shift7 to i8
  %phi5_11_save6_p7 = getelementptr i8, ptr %phi5_11_save6_ptr, i64 7
  store i8 %phi5_11_save6_byte7, ptr %phi5_11_save6_p7, align 1
  %phi5_11_save7_ptr = getelementptr i8, ptr %frame, i64 152
  %phi5_11_save7_byte0 = trunc i64 %phi5_11_old7 to i8
  %phi5_11_save7_p0 = getelementptr i8, ptr %phi5_11_save7_ptr, i64 0
  store i8 %phi5_11_save7_byte0, ptr %phi5_11_save7_p0, align 1
  %phi5_11_save7_shift1 = lshr i64 %phi5_11_old7, 8
  %phi5_11_save7_byte1 = trunc i64 %phi5_11_save7_shift1 to i8
  %phi5_11_save7_p1 = getelementptr i8, ptr %phi5_11_save7_ptr, i64 1
  store i8 %phi5_11_save7_byte1, ptr %phi5_11_save7_p1, align 1
  %phi5_11_save7_shift2 = lshr i64 %phi5_11_old7, 16
  %phi5_11_save7_byte2 = trunc i64 %phi5_11_save7_shift2 to i8
  %phi5_11_save7_p2 = getelementptr i8, ptr %phi5_11_save7_ptr, i64 2
  store i8 %phi5_11_save7_byte2, ptr %phi5_11_save7_p2, align 1
  %phi5_11_save7_shift3 = lshr i64 %phi5_11_old7, 24
  %phi5_11_save7_byte3 = trunc i64 %phi5_11_save7_shift3 to i8
  %phi5_11_save7_p3 = getelementptr i8, ptr %phi5_11_save7_ptr, i64 3
  store i8 %phi5_11_save7_byte3, ptr %phi5_11_save7_p3, align 1
  %phi5_11_save7_shift4 = lshr i64 %phi5_11_old7, 32
  %phi5_11_save7_byte4 = trunc i64 %phi5_11_save7_shift4 to i8
  %phi5_11_save7_p4 = getelementptr i8, ptr %phi5_11_save7_ptr, i64 4
  store i8 %phi5_11_save7_byte4, ptr %phi5_11_save7_p4, align 1
  %phi5_11_save7_shift5 = lshr i64 %phi5_11_old7, 40
  %phi5_11_save7_byte5 = trunc i64 %phi5_11_save7_shift5 to i8
  %phi5_11_save7_p5 = getelementptr i8, ptr %phi5_11_save7_ptr, i64 5
  store i8 %phi5_11_save7_byte5, ptr %phi5_11_save7_p5, align 1
  %phi5_11_save7_shift6 = lshr i64 %phi5_11_old7, 48
  %phi5_11_save7_byte6 = trunc i64 %phi5_11_save7_shift6 to i8
  %phi5_11_save7_p6 = getelementptr i8, ptr %phi5_11_save7_ptr, i64 6
  store i8 %phi5_11_save7_byte6, ptr %phi5_11_save7_p6, align 1
  %phi5_11_save7_shift7 = lshr i64 %phi5_11_old7, 56
  %phi5_11_save7_byte7 = trunc i64 %phi5_11_save7_shift7 to i8
  %phi5_11_save7_p7 = getelementptr i8, ptr %phi5_11_save7_ptr, i64 7
  store i8 %phi5_11_save7_byte7, ptr %phi5_11_save7_p7, align 1
  %phi5_11_save8_ptr = getelementptr i8, ptr %frame, i64 160
  %phi5_11_save8_byte0 = trunc i64 %phi5_11_old8 to i8
  %phi5_11_save8_p0 = getelementptr i8, ptr %phi5_11_save8_ptr, i64 0
  store i8 %phi5_11_save8_byte0, ptr %phi5_11_save8_p0, align 1
  %phi5_11_save8_shift1 = lshr i64 %phi5_11_old8, 8
  %phi5_11_save8_byte1 = trunc i64 %phi5_11_save8_shift1 to i8
  %phi5_11_save8_p1 = getelementptr i8, ptr %phi5_11_save8_ptr, i64 1
  store i8 %phi5_11_save8_byte1, ptr %phi5_11_save8_p1, align 1
  %phi5_11_save8_shift2 = lshr i64 %phi5_11_old8, 16
  %phi5_11_save8_byte2 = trunc i64 %phi5_11_save8_shift2 to i8
  %phi5_11_save8_p2 = getelementptr i8, ptr %phi5_11_save8_ptr, i64 2
  store i8 %phi5_11_save8_byte2, ptr %phi5_11_save8_p2, align 1
  %phi5_11_save8_shift3 = lshr i64 %phi5_11_old8, 24
  %phi5_11_save8_byte3 = trunc i64 %phi5_11_save8_shift3 to i8
  %phi5_11_save8_p3 = getelementptr i8, ptr %phi5_11_save8_ptr, i64 3
  store i8 %phi5_11_save8_byte3, ptr %phi5_11_save8_p3, align 1
  %phi5_11_save8_shift4 = lshr i64 %phi5_11_old8, 32
  %phi5_11_save8_byte4 = trunc i64 %phi5_11_save8_shift4 to i8
  %phi5_11_save8_p4 = getelementptr i8, ptr %phi5_11_save8_ptr, i64 4
  store i8 %phi5_11_save8_byte4, ptr %phi5_11_save8_p4, align 1
  %phi5_11_save8_shift5 = lshr i64 %phi5_11_old8, 40
  %phi5_11_save8_byte5 = trunc i64 %phi5_11_save8_shift5 to i8
  %phi5_11_save8_p5 = getelementptr i8, ptr %phi5_11_save8_ptr, i64 5
  store i8 %phi5_11_save8_byte5, ptr %phi5_11_save8_p5, align 1
  %phi5_11_save8_shift6 = lshr i64 %phi5_11_old8, 48
  %phi5_11_save8_byte6 = trunc i64 %phi5_11_save8_shift6 to i8
  %phi5_11_save8_p6 = getelementptr i8, ptr %phi5_11_save8_ptr, i64 6
  store i8 %phi5_11_save8_byte6, ptr %phi5_11_save8_p6, align 1
  %phi5_11_save8_shift7 = lshr i64 %phi5_11_old8, 56
  %phi5_11_save8_byte7 = trunc i64 %phi5_11_save8_shift7 to i8
  %phi5_11_save8_p7 = getelementptr i8, ptr %phi5_11_save8_ptr, i64 7
  store i8 %phi5_11_save8_byte7, ptr %phi5_11_save8_p7, align 1
  %phi5_11_save9_ptr = getelementptr i8, ptr %frame, i64 168
  %phi5_11_save9_byte0 = trunc i64 %phi5_11_old9 to i8
  %phi5_11_save9_p0 = getelementptr i8, ptr %phi5_11_save9_ptr, i64 0
  store i8 %phi5_11_save9_byte0, ptr %phi5_11_save9_p0, align 1
  %phi5_11_save9_shift1 = lshr i64 %phi5_11_old9, 8
  %phi5_11_save9_byte1 = trunc i64 %phi5_11_save9_shift1 to i8
  %phi5_11_save9_p1 = getelementptr i8, ptr %phi5_11_save9_ptr, i64 1
  store i8 %phi5_11_save9_byte1, ptr %phi5_11_save9_p1, align 1
  %phi5_11_save9_shift2 = lshr i64 %phi5_11_old9, 16
  %phi5_11_save9_byte2 = trunc i64 %phi5_11_save9_shift2 to i8
  %phi5_11_save9_p2 = getelementptr i8, ptr %phi5_11_save9_ptr, i64 2
  store i8 %phi5_11_save9_byte2, ptr %phi5_11_save9_p2, align 1
  %phi5_11_save9_shift3 = lshr i64 %phi5_11_old9, 24
  %phi5_11_save9_byte3 = trunc i64 %phi5_11_save9_shift3 to i8
  %phi5_11_save9_p3 = getelementptr i8, ptr %phi5_11_save9_ptr, i64 3
  store i8 %phi5_11_save9_byte3, ptr %phi5_11_save9_p3, align 1
  %phi5_11_save9_shift4 = lshr i64 %phi5_11_old9, 32
  %phi5_11_save9_byte4 = trunc i64 %phi5_11_save9_shift4 to i8
  %phi5_11_save9_p4 = getelementptr i8, ptr %phi5_11_save9_ptr, i64 4
  store i8 %phi5_11_save9_byte4, ptr %phi5_11_save9_p4, align 1
  %phi5_11_save9_shift5 = lshr i64 %phi5_11_old9, 40
  %phi5_11_save9_byte5 = trunc i64 %phi5_11_save9_shift5 to i8
  %phi5_11_save9_p5 = getelementptr i8, ptr %phi5_11_save9_ptr, i64 5
  store i8 %phi5_11_save9_byte5, ptr %phi5_11_save9_p5, align 1
  %phi5_11_save9_shift6 = lshr i64 %phi5_11_old9, 48
  %phi5_11_save9_byte6 = trunc i64 %phi5_11_save9_shift6 to i8
  %phi5_11_save9_p6 = getelementptr i8, ptr %phi5_11_save9_ptr, i64 6
  store i8 %phi5_11_save9_byte6, ptr %phi5_11_save9_p6, align 1
  %phi5_11_save9_shift7 = lshr i64 %phi5_11_old9, 56
  %phi5_11_save9_byte7 = trunc i64 %phi5_11_save9_shift7 to i8
  %phi5_11_save9_p7 = getelementptr i8, ptr %phi5_11_save9_ptr, i64 7
  store i8 %phi5_11_save9_byte7, ptr %phi5_11_save9_p7, align 1
  %phi5_11_save10_ptr = getelementptr i8, ptr %frame, i64 176
  %phi5_11_save10_byte0 = trunc i64 %phi5_11_old10 to i8
  %phi5_11_save10_p0 = getelementptr i8, ptr %phi5_11_save10_ptr, i64 0
  store i8 %phi5_11_save10_byte0, ptr %phi5_11_save10_p0, align 1
  %phi5_11_save10_shift1 = lshr i64 %phi5_11_old10, 8
  %phi5_11_save10_byte1 = trunc i64 %phi5_11_save10_shift1 to i8
  %phi5_11_save10_p1 = getelementptr i8, ptr %phi5_11_save10_ptr, i64 1
  store i8 %phi5_11_save10_byte1, ptr %phi5_11_save10_p1, align 1
  %phi5_11_save10_shift2 = lshr i64 %phi5_11_old10, 16
  %phi5_11_save10_byte2 = trunc i64 %phi5_11_save10_shift2 to i8
  %phi5_11_save10_p2 = getelementptr i8, ptr %phi5_11_save10_ptr, i64 2
  store i8 %phi5_11_save10_byte2, ptr %phi5_11_save10_p2, align 1
  %phi5_11_save10_shift3 = lshr i64 %phi5_11_old10, 24
  %phi5_11_save10_byte3 = trunc i64 %phi5_11_save10_shift3 to i8
  %phi5_11_save10_p3 = getelementptr i8, ptr %phi5_11_save10_ptr, i64 3
  store i8 %phi5_11_save10_byte3, ptr %phi5_11_save10_p3, align 1
  %phi5_11_save10_shift4 = lshr i64 %phi5_11_old10, 32
  %phi5_11_save10_byte4 = trunc i64 %phi5_11_save10_shift4 to i8
  %phi5_11_save10_p4 = getelementptr i8, ptr %phi5_11_save10_ptr, i64 4
  store i8 %phi5_11_save10_byte4, ptr %phi5_11_save10_p4, align 1
  %phi5_11_save10_shift5 = lshr i64 %phi5_11_old10, 40
  %phi5_11_save10_byte5 = trunc i64 %phi5_11_save10_shift5 to i8
  %phi5_11_save10_p5 = getelementptr i8, ptr %phi5_11_save10_ptr, i64 5
  store i8 %phi5_11_save10_byte5, ptr %phi5_11_save10_p5, align 1
  %phi5_11_save10_shift6 = lshr i64 %phi5_11_old10, 48
  %phi5_11_save10_byte6 = trunc i64 %phi5_11_save10_shift6 to i8
  %phi5_11_save10_p6 = getelementptr i8, ptr %phi5_11_save10_ptr, i64 6
  store i8 %phi5_11_save10_byte6, ptr %phi5_11_save10_p6, align 1
  %phi5_11_save10_shift7 = lshr i64 %phi5_11_old10, 56
  %phi5_11_save10_byte7 = trunc i64 %phi5_11_save10_shift7 to i8
  %phi5_11_save10_p7 = getelementptr i8, ptr %phi5_11_save10_ptr, i64 7
  store i8 %phi5_11_save10_byte7, ptr %phi5_11_save10_p7, align 1
  store i32 6, ptr %pc_ptr, align 1
  br label %dispatch
step6:
  %fuel6 = load i32, ptr %fuel, align 1
  %hasfuel6 = icmp ne i32 %fuel6, 0
  br i1 %hasfuel6, label %execute6, label %yield
execute6:
  %remaining6 = sub i32 %fuel6, 1
  store i32 %remaining6, ptr %fuel, align 1
  %step6_r6_ptr = getelementptr i8, ptr %frame, i64 144
  %step6_r6_p0 = getelementptr i8, ptr %step6_r6_ptr, i64 0
  %step6_r6_raw0 = load i8, ptr %step6_r6_p0, align 1
  %step6_r6_wide0 = zext i8 %step6_r6_raw0 to i64
  %step6_r6_acc0 = or i64 0, %step6_r6_wide0
  %step6_r6_p1 = getelementptr i8, ptr %step6_r6_ptr, i64 1
  %step6_r6_raw1 = load i8, ptr %step6_r6_p1, align 1
  %step6_r6_wide1 = zext i8 %step6_r6_raw1 to i64
  %step6_r6_shift1 = shl i64 %step6_r6_wide1, 8
  %step6_r6_acc1 = or i64 %step6_r6_acc0, %step6_r6_shift1
  %step6_r6_p2 = getelementptr i8, ptr %step6_r6_ptr, i64 2
  %step6_r6_raw2 = load i8, ptr %step6_r6_p2, align 1
  %step6_r6_wide2 = zext i8 %step6_r6_raw2 to i64
  %step6_r6_shift2 = shl i64 %step6_r6_wide2, 16
  %step6_r6_acc2 = or i64 %step6_r6_acc1, %step6_r6_shift2
  %step6_r6_p3 = getelementptr i8, ptr %step6_r6_ptr, i64 3
  %step6_r6_raw3 = load i8, ptr %step6_r6_p3, align 1
  %step6_r6_wide3 = zext i8 %step6_r6_raw3 to i64
  %step6_r6_shift3 = shl i64 %step6_r6_wide3, 24
  %step6_r6_acc3 = or i64 %step6_r6_acc2, %step6_r6_shift3
  %step6_r6_p4 = getelementptr i8, ptr %step6_r6_ptr, i64 4
  %step6_r6_raw4 = load i8, ptr %step6_r6_p4, align 1
  %step6_r6_wide4 = zext i8 %step6_r6_raw4 to i64
  %step6_r6_shift4 = shl i64 %step6_r6_wide4, 32
  %step6_r6_acc4 = or i64 %step6_r6_acc3, %step6_r6_shift4
  %step6_r6_p5 = getelementptr i8, ptr %step6_r6_ptr, i64 5
  %step6_r6_raw5 = load i8, ptr %step6_r6_p5, align 1
  %step6_r6_wide5 = zext i8 %step6_r6_raw5 to i64
  %step6_r6_shift5 = shl i64 %step6_r6_wide5, 40
  %step6_r6_acc5 = or i64 %step6_r6_acc4, %step6_r6_shift5
  %step6_r6_p6 = getelementptr i8, ptr %step6_r6_ptr, i64 6
  %step6_r6_raw6 = load i8, ptr %step6_r6_p6, align 1
  %step6_r6_wide6 = zext i8 %step6_r6_raw6 to i64
  %step6_r6_shift6 = shl i64 %step6_r6_wide6, 48
  %step6_r6_acc6 = or i64 %step6_r6_acc5, %step6_r6_shift6
  %step6_r6_p7 = getelementptr i8, ptr %step6_r6_ptr, i64 7
  %step6_r6_raw7 = load i8, ptr %step6_r6_p7, align 1
  %step6_r6_wide7 = zext i8 %step6_r6_raw7 to i64
  %step6_r6_shift7 = shl i64 %step6_r6_wide7, 56
  %step6_r6 = or i64 %step6_r6_acc6, %step6_r6_shift7
  %step6_r7_ptr = getelementptr i8, ptr %frame, i64 152
  %step6_r7_p0 = getelementptr i8, ptr %step6_r7_ptr, i64 0
  %step6_r7_raw0 = load i8, ptr %step6_r7_p0, align 1
  %step6_r7_wide0 = zext i8 %step6_r7_raw0 to i64
  %step6_r7_acc0 = or i64 0, %step6_r7_wide0
  %step6_r7_p1 = getelementptr i8, ptr %step6_r7_ptr, i64 1
  %step6_r7_raw1 = load i8, ptr %step6_r7_p1, align 1
  %step6_r7_wide1 = zext i8 %step6_r7_raw1 to i64
  %step6_r7_shift1 = shl i64 %step6_r7_wide1, 8
  %step6_r7_acc1 = or i64 %step6_r7_acc0, %step6_r7_shift1
  %step6_r7_p2 = getelementptr i8, ptr %step6_r7_ptr, i64 2
  %step6_r7_raw2 = load i8, ptr %step6_r7_p2, align 1
  %step6_r7_wide2 = zext i8 %step6_r7_raw2 to i64
  %step6_r7_shift2 = shl i64 %step6_r7_wide2, 16
  %step6_r7_acc2 = or i64 %step6_r7_acc1, %step6_r7_shift2
  %step6_r7_p3 = getelementptr i8, ptr %step6_r7_ptr, i64 3
  %step6_r7_raw3 = load i8, ptr %step6_r7_p3, align 1
  %step6_r7_wide3 = zext i8 %step6_r7_raw3 to i64
  %step6_r7_shift3 = shl i64 %step6_r7_wide3, 24
  %step6_r7_acc3 = or i64 %step6_r7_acc2, %step6_r7_shift3
  %step6_r7_p4 = getelementptr i8, ptr %step6_r7_ptr, i64 4
  %step6_r7_raw4 = load i8, ptr %step6_r7_p4, align 1
  %step6_r7_wide4 = zext i8 %step6_r7_raw4 to i64
  %step6_r7_shift4 = shl i64 %step6_r7_wide4, 32
  %step6_r7_acc4 = or i64 %step6_r7_acc3, %step6_r7_shift4
  %step6_r7_p5 = getelementptr i8, ptr %step6_r7_ptr, i64 5
  %step6_r7_raw5 = load i8, ptr %step6_r7_p5, align 1
  %step6_r7_wide5 = zext i8 %step6_r7_raw5 to i64
  %step6_r7_shift5 = shl i64 %step6_r7_wide5, 40
  %step6_r7_acc5 = or i64 %step6_r7_acc4, %step6_r7_shift5
  %step6_r7_p6 = getelementptr i8, ptr %step6_r7_ptr, i64 6
  %step6_r7_raw6 = load i8, ptr %step6_r7_p6, align 1
  %step6_r7_wide6 = zext i8 %step6_r7_raw6 to i64
  %step6_r7_shift6 = shl i64 %step6_r7_wide6, 48
  %step6_r7_acc6 = or i64 %step6_r7_acc5, %step6_r7_shift6
  %step6_r7_p7 = getelementptr i8, ptr %step6_r7_ptr, i64 7
  %step6_r7_raw7 = load i8, ptr %step6_r7_p7, align 1
  %step6_r7_wide7 = zext i8 %step6_r7_raw7 to i64
  %step6_r7_shift7 = shl i64 %step6_r7_wide7, 56
  %step6_r7 = or i64 %step6_r7_acc6, %step6_r7_shift7
  %step6_r11 = icmp ult i64 %step6_r6, %step6_r7
  %save6_r11_ptr = getelementptr i8, ptr %frame, i64 184
  %save6_r11_byte = zext i1 %step6_r11 to i8
  store i8 %save6_r11_byte, ptr %save6_r11_ptr, align 1
  store i32 7, ptr %pc_ptr, align 1
  br label %dispatch
step7:
  %fuel7 = load i32, ptr %fuel, align 1
  %hasfuel7 = icmp ne i32 %fuel7, 0
  br i1 %hasfuel7, label %execute7, label %yield
execute7:
  %remaining7 = sub i32 %fuel7, 1
  store i32 %remaining7, ptr %fuel, align 1
  %branch7_ptr = getelementptr i8, ptr %frame, i64 184
  %branch7_byte = load i8, ptr %branch7_ptr, align 1
  %branch7_valid = icmp ule i8 %branch7_byte, 1
  br i1 %branch7_valid, label %branch7_step7_good, label %actor_failure
branch7_step7_good:
  %branch7 = icmp eq i8 %branch7_byte, 1
  store i32 1, ptr %pred_ptr, align 1
  %nextpc7 = select i1 %branch7, i32 8, i32 20
  store i32 %nextpc7, ptr %pc_ptr, align 1
  br label %dispatch
step8:
  %fuel8 = load i32, ptr %fuel, align 1
  %hasfuel8 = icmp ne i32 %fuel8, 0
  br i1 %hasfuel8, label %execute8, label %yield
execute8:
  %remaining8 = sub i32 %fuel8, 1
  store i32 %remaining8, ptr %fuel, align 1
  store i32 9, ptr %pc_ptr, align 1
  br label %dispatch
step9:
  %fuel9 = load i32, ptr %fuel, align 1
  %hasfuel9 = icmp ne i32 %fuel9, 0
  br i1 %hasfuel9, label %execute9, label %yield
execute9:
  %remaining9 = sub i32 %fuel9, 1
  store i32 %remaining9, ptr %fuel, align 1
  %step9_r12 = add i64 0, 48271
  %save9_r12_ptr = getelementptr i8, ptr %frame, i64 185
  %save9_r12_byte0 = trunc i64 %step9_r12 to i8
  %save9_r12_p0 = getelementptr i8, ptr %save9_r12_ptr, i64 0
  store i8 %save9_r12_byte0, ptr %save9_r12_p0, align 1
  %save9_r12_shift1 = lshr i64 %step9_r12, 8
  %save9_r12_byte1 = trunc i64 %save9_r12_shift1 to i8
  %save9_r12_p1 = getelementptr i8, ptr %save9_r12_ptr, i64 1
  store i8 %save9_r12_byte1, ptr %save9_r12_p1, align 1
  %save9_r12_shift2 = lshr i64 %step9_r12, 16
  %save9_r12_byte2 = trunc i64 %save9_r12_shift2 to i8
  %save9_r12_p2 = getelementptr i8, ptr %save9_r12_ptr, i64 2
  store i8 %save9_r12_byte2, ptr %save9_r12_p2, align 1
  %save9_r12_shift3 = lshr i64 %step9_r12, 24
  %save9_r12_byte3 = trunc i64 %save9_r12_shift3 to i8
  %save9_r12_p3 = getelementptr i8, ptr %save9_r12_ptr, i64 3
  store i8 %save9_r12_byte3, ptr %save9_r12_p3, align 1
  %save9_r12_shift4 = lshr i64 %step9_r12, 32
  %save9_r12_byte4 = trunc i64 %save9_r12_shift4 to i8
  %save9_r12_p4 = getelementptr i8, ptr %save9_r12_ptr, i64 4
  store i8 %save9_r12_byte4, ptr %save9_r12_p4, align 1
  %save9_r12_shift5 = lshr i64 %step9_r12, 40
  %save9_r12_byte5 = trunc i64 %save9_r12_shift5 to i8
  %save9_r12_p5 = getelementptr i8, ptr %save9_r12_ptr, i64 5
  store i8 %save9_r12_byte5, ptr %save9_r12_p5, align 1
  %save9_r12_shift6 = lshr i64 %step9_r12, 48
  %save9_r12_byte6 = trunc i64 %save9_r12_shift6 to i8
  %save9_r12_p6 = getelementptr i8, ptr %save9_r12_ptr, i64 6
  store i8 %save9_r12_byte6, ptr %save9_r12_p6, align 1
  %save9_r12_shift7 = lshr i64 %step9_r12, 56
  %save9_r12_byte7 = trunc i64 %save9_r12_shift7 to i8
  %save9_r12_p7 = getelementptr i8, ptr %save9_r12_ptr, i64 7
  store i8 %save9_r12_byte7, ptr %save9_r12_p7, align 1
  store i32 10, ptr %pc_ptr, align 1
  br label %dispatch
step10:
  %fuel10 = load i32, ptr %fuel, align 1
  %hasfuel10 = icmp ne i32 %fuel10, 0
  br i1 %hasfuel10, label %execute10, label %yield
execute10:
  %remaining10 = sub i32 %fuel10, 1
  store i32 %remaining10, ptr %fuel, align 1
  %step10_r10_ptr = getelementptr i8, ptr %frame, i64 176
  %step10_r10_p0 = getelementptr i8, ptr %step10_r10_ptr, i64 0
  %step10_r10_raw0 = load i8, ptr %step10_r10_p0, align 1
  %step10_r10_wide0 = zext i8 %step10_r10_raw0 to i64
  %step10_r10_acc0 = or i64 0, %step10_r10_wide0
  %step10_r10_p1 = getelementptr i8, ptr %step10_r10_ptr, i64 1
  %step10_r10_raw1 = load i8, ptr %step10_r10_p1, align 1
  %step10_r10_wide1 = zext i8 %step10_r10_raw1 to i64
  %step10_r10_shift1 = shl i64 %step10_r10_wide1, 8
  %step10_r10_acc1 = or i64 %step10_r10_acc0, %step10_r10_shift1
  %step10_r10_p2 = getelementptr i8, ptr %step10_r10_ptr, i64 2
  %step10_r10_raw2 = load i8, ptr %step10_r10_p2, align 1
  %step10_r10_wide2 = zext i8 %step10_r10_raw2 to i64
  %step10_r10_shift2 = shl i64 %step10_r10_wide2, 16
  %step10_r10_acc2 = or i64 %step10_r10_acc1, %step10_r10_shift2
  %step10_r10_p3 = getelementptr i8, ptr %step10_r10_ptr, i64 3
  %step10_r10_raw3 = load i8, ptr %step10_r10_p3, align 1
  %step10_r10_wide3 = zext i8 %step10_r10_raw3 to i64
  %step10_r10_shift3 = shl i64 %step10_r10_wide3, 24
  %step10_r10_acc3 = or i64 %step10_r10_acc2, %step10_r10_shift3
  %step10_r10_p4 = getelementptr i8, ptr %step10_r10_ptr, i64 4
  %step10_r10_raw4 = load i8, ptr %step10_r10_p4, align 1
  %step10_r10_wide4 = zext i8 %step10_r10_raw4 to i64
  %step10_r10_shift4 = shl i64 %step10_r10_wide4, 32
  %step10_r10_acc4 = or i64 %step10_r10_acc3, %step10_r10_shift4
  %step10_r10_p5 = getelementptr i8, ptr %step10_r10_ptr, i64 5
  %step10_r10_raw5 = load i8, ptr %step10_r10_p5, align 1
  %step10_r10_wide5 = zext i8 %step10_r10_raw5 to i64
  %step10_r10_shift5 = shl i64 %step10_r10_wide5, 40
  %step10_r10_acc5 = or i64 %step10_r10_acc4, %step10_r10_shift5
  %step10_r10_p6 = getelementptr i8, ptr %step10_r10_ptr, i64 6
  %step10_r10_raw6 = load i8, ptr %step10_r10_p6, align 1
  %step10_r10_wide6 = zext i8 %step10_r10_raw6 to i64
  %step10_r10_shift6 = shl i64 %step10_r10_wide6, 48
  %step10_r10_acc6 = or i64 %step10_r10_acc5, %step10_r10_shift6
  %step10_r10_p7 = getelementptr i8, ptr %step10_r10_ptr, i64 7
  %step10_r10_raw7 = load i8, ptr %step10_r10_p7, align 1
  %step10_r10_wide7 = zext i8 %step10_r10_raw7 to i64
  %step10_r10_shift7 = shl i64 %step10_r10_wide7, 56
  %step10_r10 = or i64 %step10_r10_acc6, %step10_r10_shift7
  %step10_r12_ptr = getelementptr i8, ptr %frame, i64 185
  %step10_r12_p0 = getelementptr i8, ptr %step10_r12_ptr, i64 0
  %step10_r12_raw0 = load i8, ptr %step10_r12_p0, align 1
  %step10_r12_wide0 = zext i8 %step10_r12_raw0 to i64
  %step10_r12_acc0 = or i64 0, %step10_r12_wide0
  %step10_r12_p1 = getelementptr i8, ptr %step10_r12_ptr, i64 1
  %step10_r12_raw1 = load i8, ptr %step10_r12_p1, align 1
  %step10_r12_wide1 = zext i8 %step10_r12_raw1 to i64
  %step10_r12_shift1 = shl i64 %step10_r12_wide1, 8
  %step10_r12_acc1 = or i64 %step10_r12_acc0, %step10_r12_shift1
  %step10_r12_p2 = getelementptr i8, ptr %step10_r12_ptr, i64 2
  %step10_r12_raw2 = load i8, ptr %step10_r12_p2, align 1
  %step10_r12_wide2 = zext i8 %step10_r12_raw2 to i64
  %step10_r12_shift2 = shl i64 %step10_r12_wide2, 16
  %step10_r12_acc2 = or i64 %step10_r12_acc1, %step10_r12_shift2
  %step10_r12_p3 = getelementptr i8, ptr %step10_r12_ptr, i64 3
  %step10_r12_raw3 = load i8, ptr %step10_r12_p3, align 1
  %step10_r12_wide3 = zext i8 %step10_r12_raw3 to i64
  %step10_r12_shift3 = shl i64 %step10_r12_wide3, 24
  %step10_r12_acc3 = or i64 %step10_r12_acc2, %step10_r12_shift3
  %step10_r12_p4 = getelementptr i8, ptr %step10_r12_ptr, i64 4
  %step10_r12_raw4 = load i8, ptr %step10_r12_p4, align 1
  %step10_r12_wide4 = zext i8 %step10_r12_raw4 to i64
  %step10_r12_shift4 = shl i64 %step10_r12_wide4, 32
  %step10_r12_acc4 = or i64 %step10_r12_acc3, %step10_r12_shift4
  %step10_r12_p5 = getelementptr i8, ptr %step10_r12_ptr, i64 5
  %step10_r12_raw5 = load i8, ptr %step10_r12_p5, align 1
  %step10_r12_wide5 = zext i8 %step10_r12_raw5 to i64
  %step10_r12_shift5 = shl i64 %step10_r12_wide5, 40
  %step10_r12_acc5 = or i64 %step10_r12_acc4, %step10_r12_shift5
  %step10_r12_p6 = getelementptr i8, ptr %step10_r12_ptr, i64 6
  %step10_r12_raw6 = load i8, ptr %step10_r12_p6, align 1
  %step10_r12_wide6 = zext i8 %step10_r12_raw6 to i64
  %step10_r12_shift6 = shl i64 %step10_r12_wide6, 48
  %step10_r12_acc6 = or i64 %step10_r12_acc5, %step10_r12_shift6
  %step10_r12_p7 = getelementptr i8, ptr %step10_r12_ptr, i64 7
  %step10_r12_raw7 = load i8, ptr %step10_r12_p7, align 1
  %step10_r12_wide7 = zext i8 %step10_r12_raw7 to i64
  %step10_r12_shift7 = shl i64 %step10_r12_wide7, 56
  %step10_r12 = or i64 %step10_r12_acc6, %step10_r12_shift7
  %ntmp0 = call { i64, i1 } @llvm.umul.with.overflow.i64(i64 %step10_r10, i64 %step10_r12)
  %step10_r13 = extractvalue { i64, i1 } %ntmp0, 0
  %ntmp1 = extractvalue { i64, i1 } %ntmp0, 1
  %ntmp2 = xor i1 %ntmp1, true
  br i1 %ntmp2, label %nestedok3, label %actor_failure
nestedok3:
  %save10_r13_ptr = getelementptr i8, ptr %frame, i64 193
  %save10_r13_byte0 = trunc i64 %step10_r13 to i8
  %save10_r13_p0 = getelementptr i8, ptr %save10_r13_ptr, i64 0
  store i8 %save10_r13_byte0, ptr %save10_r13_p0, align 1
  %save10_r13_shift1 = lshr i64 %step10_r13, 8
  %save10_r13_byte1 = trunc i64 %save10_r13_shift1 to i8
  %save10_r13_p1 = getelementptr i8, ptr %save10_r13_ptr, i64 1
  store i8 %save10_r13_byte1, ptr %save10_r13_p1, align 1
  %save10_r13_shift2 = lshr i64 %step10_r13, 16
  %save10_r13_byte2 = trunc i64 %save10_r13_shift2 to i8
  %save10_r13_p2 = getelementptr i8, ptr %save10_r13_ptr, i64 2
  store i8 %save10_r13_byte2, ptr %save10_r13_p2, align 1
  %save10_r13_shift3 = lshr i64 %step10_r13, 24
  %save10_r13_byte3 = trunc i64 %save10_r13_shift3 to i8
  %save10_r13_p3 = getelementptr i8, ptr %save10_r13_ptr, i64 3
  store i8 %save10_r13_byte3, ptr %save10_r13_p3, align 1
  %save10_r13_shift4 = lshr i64 %step10_r13, 32
  %save10_r13_byte4 = trunc i64 %save10_r13_shift4 to i8
  %save10_r13_p4 = getelementptr i8, ptr %save10_r13_ptr, i64 4
  store i8 %save10_r13_byte4, ptr %save10_r13_p4, align 1
  %save10_r13_shift5 = lshr i64 %step10_r13, 40
  %save10_r13_byte5 = trunc i64 %save10_r13_shift5 to i8
  %save10_r13_p5 = getelementptr i8, ptr %save10_r13_ptr, i64 5
  store i8 %save10_r13_byte5, ptr %save10_r13_p5, align 1
  %save10_r13_shift6 = lshr i64 %step10_r13, 48
  %save10_r13_byte6 = trunc i64 %save10_r13_shift6 to i8
  %save10_r13_p6 = getelementptr i8, ptr %save10_r13_ptr, i64 6
  store i8 %save10_r13_byte6, ptr %save10_r13_p6, align 1
  %save10_r13_shift7 = lshr i64 %step10_r13, 56
  %save10_r13_byte7 = trunc i64 %save10_r13_shift7 to i8
  %save10_r13_p7 = getelementptr i8, ptr %save10_r13_ptr, i64 7
  store i8 %save10_r13_byte7, ptr %save10_r13_p7, align 1
  store i32 11, ptr %pc_ptr, align 1
  br label %dispatch
step11:
  %fuel11 = load i32, ptr %fuel, align 1
  %hasfuel11 = icmp ne i32 %fuel11, 0
  br i1 %hasfuel11, label %execute11, label %yield
execute11:
  %remaining11 = sub i32 %fuel11, 1
  store i32 %remaining11, ptr %fuel, align 1
  %step11_r14 = add i64 0, 1
  %save11_r14_ptr = getelementptr i8, ptr %frame, i64 201
  %save11_r14_byte0 = trunc i64 %step11_r14 to i8
  %save11_r14_p0 = getelementptr i8, ptr %save11_r14_ptr, i64 0
  store i8 %save11_r14_byte0, ptr %save11_r14_p0, align 1
  %save11_r14_shift1 = lshr i64 %step11_r14, 8
  %save11_r14_byte1 = trunc i64 %save11_r14_shift1 to i8
  %save11_r14_p1 = getelementptr i8, ptr %save11_r14_ptr, i64 1
  store i8 %save11_r14_byte1, ptr %save11_r14_p1, align 1
  %save11_r14_shift2 = lshr i64 %step11_r14, 16
  %save11_r14_byte2 = trunc i64 %save11_r14_shift2 to i8
  %save11_r14_p2 = getelementptr i8, ptr %save11_r14_ptr, i64 2
  store i8 %save11_r14_byte2, ptr %save11_r14_p2, align 1
  %save11_r14_shift3 = lshr i64 %step11_r14, 24
  %save11_r14_byte3 = trunc i64 %save11_r14_shift3 to i8
  %save11_r14_p3 = getelementptr i8, ptr %save11_r14_ptr, i64 3
  store i8 %save11_r14_byte3, ptr %save11_r14_p3, align 1
  %save11_r14_shift4 = lshr i64 %step11_r14, 32
  %save11_r14_byte4 = trunc i64 %save11_r14_shift4 to i8
  %save11_r14_p4 = getelementptr i8, ptr %save11_r14_ptr, i64 4
  store i8 %save11_r14_byte4, ptr %save11_r14_p4, align 1
  %save11_r14_shift5 = lshr i64 %step11_r14, 40
  %save11_r14_byte5 = trunc i64 %save11_r14_shift5 to i8
  %save11_r14_p5 = getelementptr i8, ptr %save11_r14_ptr, i64 5
  store i8 %save11_r14_byte5, ptr %save11_r14_p5, align 1
  %save11_r14_shift6 = lshr i64 %step11_r14, 48
  %save11_r14_byte6 = trunc i64 %save11_r14_shift6 to i8
  %save11_r14_p6 = getelementptr i8, ptr %save11_r14_ptr, i64 6
  store i8 %save11_r14_byte6, ptr %save11_r14_p6, align 1
  %save11_r14_shift7 = lshr i64 %step11_r14, 56
  %save11_r14_byte7 = trunc i64 %save11_r14_shift7 to i8
  %save11_r14_p7 = getelementptr i8, ptr %save11_r14_ptr, i64 7
  store i8 %save11_r14_byte7, ptr %save11_r14_p7, align 1
  store i32 12, ptr %pc_ptr, align 1
  br label %dispatch
step12:
  %fuel12 = load i32, ptr %fuel, align 1
  %hasfuel12 = icmp ne i32 %fuel12, 0
  br i1 %hasfuel12, label %execute12, label %yield
execute12:
  %remaining12 = sub i32 %fuel12, 1
  store i32 %remaining12, ptr %fuel, align 1
  %step12_r13_ptr = getelementptr i8, ptr %frame, i64 193
  %step12_r13_p0 = getelementptr i8, ptr %step12_r13_ptr, i64 0
  %step12_r13_raw0 = load i8, ptr %step12_r13_p0, align 1
  %step12_r13_wide0 = zext i8 %step12_r13_raw0 to i64
  %step12_r13_acc0 = or i64 0, %step12_r13_wide0
  %step12_r13_p1 = getelementptr i8, ptr %step12_r13_ptr, i64 1
  %step12_r13_raw1 = load i8, ptr %step12_r13_p1, align 1
  %step12_r13_wide1 = zext i8 %step12_r13_raw1 to i64
  %step12_r13_shift1 = shl i64 %step12_r13_wide1, 8
  %step12_r13_acc1 = or i64 %step12_r13_acc0, %step12_r13_shift1
  %step12_r13_p2 = getelementptr i8, ptr %step12_r13_ptr, i64 2
  %step12_r13_raw2 = load i8, ptr %step12_r13_p2, align 1
  %step12_r13_wide2 = zext i8 %step12_r13_raw2 to i64
  %step12_r13_shift2 = shl i64 %step12_r13_wide2, 16
  %step12_r13_acc2 = or i64 %step12_r13_acc1, %step12_r13_shift2
  %step12_r13_p3 = getelementptr i8, ptr %step12_r13_ptr, i64 3
  %step12_r13_raw3 = load i8, ptr %step12_r13_p3, align 1
  %step12_r13_wide3 = zext i8 %step12_r13_raw3 to i64
  %step12_r13_shift3 = shl i64 %step12_r13_wide3, 24
  %step12_r13_acc3 = or i64 %step12_r13_acc2, %step12_r13_shift3
  %step12_r13_p4 = getelementptr i8, ptr %step12_r13_ptr, i64 4
  %step12_r13_raw4 = load i8, ptr %step12_r13_p4, align 1
  %step12_r13_wide4 = zext i8 %step12_r13_raw4 to i64
  %step12_r13_shift4 = shl i64 %step12_r13_wide4, 32
  %step12_r13_acc4 = or i64 %step12_r13_acc3, %step12_r13_shift4
  %step12_r13_p5 = getelementptr i8, ptr %step12_r13_ptr, i64 5
  %step12_r13_raw5 = load i8, ptr %step12_r13_p5, align 1
  %step12_r13_wide5 = zext i8 %step12_r13_raw5 to i64
  %step12_r13_shift5 = shl i64 %step12_r13_wide5, 40
  %step12_r13_acc5 = or i64 %step12_r13_acc4, %step12_r13_shift5
  %step12_r13_p6 = getelementptr i8, ptr %step12_r13_ptr, i64 6
  %step12_r13_raw6 = load i8, ptr %step12_r13_p6, align 1
  %step12_r13_wide6 = zext i8 %step12_r13_raw6 to i64
  %step12_r13_shift6 = shl i64 %step12_r13_wide6, 48
  %step12_r13_acc6 = or i64 %step12_r13_acc5, %step12_r13_shift6
  %step12_r13_p7 = getelementptr i8, ptr %step12_r13_ptr, i64 7
  %step12_r13_raw7 = load i8, ptr %step12_r13_p7, align 1
  %step12_r13_wide7 = zext i8 %step12_r13_raw7 to i64
  %step12_r13_shift7 = shl i64 %step12_r13_wide7, 56
  %step12_r13 = or i64 %step12_r13_acc6, %step12_r13_shift7
  %step12_r14_ptr = getelementptr i8, ptr %frame, i64 201
  %step12_r14_p0 = getelementptr i8, ptr %step12_r14_ptr, i64 0
  %step12_r14_raw0 = load i8, ptr %step12_r14_p0, align 1
  %step12_r14_wide0 = zext i8 %step12_r14_raw0 to i64
  %step12_r14_acc0 = or i64 0, %step12_r14_wide0
  %step12_r14_p1 = getelementptr i8, ptr %step12_r14_ptr, i64 1
  %step12_r14_raw1 = load i8, ptr %step12_r14_p1, align 1
  %step12_r14_wide1 = zext i8 %step12_r14_raw1 to i64
  %step12_r14_shift1 = shl i64 %step12_r14_wide1, 8
  %step12_r14_acc1 = or i64 %step12_r14_acc0, %step12_r14_shift1
  %step12_r14_p2 = getelementptr i8, ptr %step12_r14_ptr, i64 2
  %step12_r14_raw2 = load i8, ptr %step12_r14_p2, align 1
  %step12_r14_wide2 = zext i8 %step12_r14_raw2 to i64
  %step12_r14_shift2 = shl i64 %step12_r14_wide2, 16
  %step12_r14_acc2 = or i64 %step12_r14_acc1, %step12_r14_shift2
  %step12_r14_p3 = getelementptr i8, ptr %step12_r14_ptr, i64 3
  %step12_r14_raw3 = load i8, ptr %step12_r14_p3, align 1
  %step12_r14_wide3 = zext i8 %step12_r14_raw3 to i64
  %step12_r14_shift3 = shl i64 %step12_r14_wide3, 24
  %step12_r14_acc3 = or i64 %step12_r14_acc2, %step12_r14_shift3
  %step12_r14_p4 = getelementptr i8, ptr %step12_r14_ptr, i64 4
  %step12_r14_raw4 = load i8, ptr %step12_r14_p4, align 1
  %step12_r14_wide4 = zext i8 %step12_r14_raw4 to i64
  %step12_r14_shift4 = shl i64 %step12_r14_wide4, 32
  %step12_r14_acc4 = or i64 %step12_r14_acc3, %step12_r14_shift4
  %step12_r14_p5 = getelementptr i8, ptr %step12_r14_ptr, i64 5
  %step12_r14_raw5 = load i8, ptr %step12_r14_p5, align 1
  %step12_r14_wide5 = zext i8 %step12_r14_raw5 to i64
  %step12_r14_shift5 = shl i64 %step12_r14_wide5, 40
  %step12_r14_acc5 = or i64 %step12_r14_acc4, %step12_r14_shift5
  %step12_r14_p6 = getelementptr i8, ptr %step12_r14_ptr, i64 6
  %step12_r14_raw6 = load i8, ptr %step12_r14_p6, align 1
  %step12_r14_wide6 = zext i8 %step12_r14_raw6 to i64
  %step12_r14_shift6 = shl i64 %step12_r14_wide6, 48
  %step12_r14_acc6 = or i64 %step12_r14_acc5, %step12_r14_shift6
  %step12_r14_p7 = getelementptr i8, ptr %step12_r14_ptr, i64 7
  %step12_r14_raw7 = load i8, ptr %step12_r14_p7, align 1
  %step12_r14_wide7 = zext i8 %step12_r14_raw7 to i64
  %step12_r14_shift7 = shl i64 %step12_r14_wide7, 56
  %step12_r14 = or i64 %step12_r14_acc6, %step12_r14_shift7
  %ntmp4 = call { i64, i1 } @llvm.uadd.with.overflow.i64(i64 %step12_r13, i64 %step12_r14)
  %step12_r15 = extractvalue { i64, i1 } %ntmp4, 0
  %ntmp5 = extractvalue { i64, i1 } %ntmp4, 1
  %ntmp6 = xor i1 %ntmp5, true
  br i1 %ntmp6, label %nestedok7, label %actor_failure
nestedok7:
  %save12_r15_ptr = getelementptr i8, ptr %frame, i64 209
  %save12_r15_byte0 = trunc i64 %step12_r15 to i8
  %save12_r15_p0 = getelementptr i8, ptr %save12_r15_ptr, i64 0
  store i8 %save12_r15_byte0, ptr %save12_r15_p0, align 1
  %save12_r15_shift1 = lshr i64 %step12_r15, 8
  %save12_r15_byte1 = trunc i64 %save12_r15_shift1 to i8
  %save12_r15_p1 = getelementptr i8, ptr %save12_r15_ptr, i64 1
  store i8 %save12_r15_byte1, ptr %save12_r15_p1, align 1
  %save12_r15_shift2 = lshr i64 %step12_r15, 16
  %save12_r15_byte2 = trunc i64 %save12_r15_shift2 to i8
  %save12_r15_p2 = getelementptr i8, ptr %save12_r15_ptr, i64 2
  store i8 %save12_r15_byte2, ptr %save12_r15_p2, align 1
  %save12_r15_shift3 = lshr i64 %step12_r15, 24
  %save12_r15_byte3 = trunc i64 %save12_r15_shift3 to i8
  %save12_r15_p3 = getelementptr i8, ptr %save12_r15_ptr, i64 3
  store i8 %save12_r15_byte3, ptr %save12_r15_p3, align 1
  %save12_r15_shift4 = lshr i64 %step12_r15, 32
  %save12_r15_byte4 = trunc i64 %save12_r15_shift4 to i8
  %save12_r15_p4 = getelementptr i8, ptr %save12_r15_ptr, i64 4
  store i8 %save12_r15_byte4, ptr %save12_r15_p4, align 1
  %save12_r15_shift5 = lshr i64 %step12_r15, 40
  %save12_r15_byte5 = trunc i64 %save12_r15_shift5 to i8
  %save12_r15_p5 = getelementptr i8, ptr %save12_r15_ptr, i64 5
  store i8 %save12_r15_byte5, ptr %save12_r15_p5, align 1
  %save12_r15_shift6 = lshr i64 %step12_r15, 48
  %save12_r15_byte6 = trunc i64 %save12_r15_shift6 to i8
  %save12_r15_p6 = getelementptr i8, ptr %save12_r15_ptr, i64 6
  store i8 %save12_r15_byte6, ptr %save12_r15_p6, align 1
  %save12_r15_shift7 = lshr i64 %step12_r15, 56
  %save12_r15_byte7 = trunc i64 %save12_r15_shift7 to i8
  %save12_r15_p7 = getelementptr i8, ptr %save12_r15_ptr, i64 7
  store i8 %save12_r15_byte7, ptr %save12_r15_p7, align 1
  store i32 13, ptr %pc_ptr, align 1
  br label %dispatch
step13:
  %fuel13 = load i32, ptr %fuel, align 1
  %hasfuel13 = icmp ne i32 %fuel13, 0
  br i1 %hasfuel13, label %execute13, label %yield
execute13:
  %remaining13 = sub i32 %fuel13, 1
  store i32 %remaining13, ptr %fuel, align 1
  %step13_r16 = add i64 0, 65521
  %save13_r16_ptr = getelementptr i8, ptr %frame, i64 217
  %save13_r16_byte0 = trunc i64 %step13_r16 to i8
  %save13_r16_p0 = getelementptr i8, ptr %save13_r16_ptr, i64 0
  store i8 %save13_r16_byte0, ptr %save13_r16_p0, align 1
  %save13_r16_shift1 = lshr i64 %step13_r16, 8
  %save13_r16_byte1 = trunc i64 %save13_r16_shift1 to i8
  %save13_r16_p1 = getelementptr i8, ptr %save13_r16_ptr, i64 1
  store i8 %save13_r16_byte1, ptr %save13_r16_p1, align 1
  %save13_r16_shift2 = lshr i64 %step13_r16, 16
  %save13_r16_byte2 = trunc i64 %save13_r16_shift2 to i8
  %save13_r16_p2 = getelementptr i8, ptr %save13_r16_ptr, i64 2
  store i8 %save13_r16_byte2, ptr %save13_r16_p2, align 1
  %save13_r16_shift3 = lshr i64 %step13_r16, 24
  %save13_r16_byte3 = trunc i64 %save13_r16_shift3 to i8
  %save13_r16_p3 = getelementptr i8, ptr %save13_r16_ptr, i64 3
  store i8 %save13_r16_byte3, ptr %save13_r16_p3, align 1
  %save13_r16_shift4 = lshr i64 %step13_r16, 32
  %save13_r16_byte4 = trunc i64 %save13_r16_shift4 to i8
  %save13_r16_p4 = getelementptr i8, ptr %save13_r16_ptr, i64 4
  store i8 %save13_r16_byte4, ptr %save13_r16_p4, align 1
  %save13_r16_shift5 = lshr i64 %step13_r16, 40
  %save13_r16_byte5 = trunc i64 %save13_r16_shift5 to i8
  %save13_r16_p5 = getelementptr i8, ptr %save13_r16_ptr, i64 5
  store i8 %save13_r16_byte5, ptr %save13_r16_p5, align 1
  %save13_r16_shift6 = lshr i64 %step13_r16, 48
  %save13_r16_byte6 = trunc i64 %save13_r16_shift6 to i8
  %save13_r16_p6 = getelementptr i8, ptr %save13_r16_ptr, i64 6
  store i8 %save13_r16_byte6, ptr %save13_r16_p6, align 1
  %save13_r16_shift7 = lshr i64 %step13_r16, 56
  %save13_r16_byte7 = trunc i64 %save13_r16_shift7 to i8
  %save13_r16_p7 = getelementptr i8, ptr %save13_r16_ptr, i64 7
  store i8 %save13_r16_byte7, ptr %save13_r16_p7, align 1
  store i32 14, ptr %pc_ptr, align 1
  br label %dispatch
step14:
  %fuel14 = load i32, ptr %fuel, align 1
  %hasfuel14 = icmp ne i32 %fuel14, 0
  br i1 %hasfuel14, label %execute14, label %yield
execute14:
  %remaining14 = sub i32 %fuel14, 1
  store i32 %remaining14, ptr %fuel, align 1
  %step14_r15_ptr = getelementptr i8, ptr %frame, i64 209
  %step14_r15_p0 = getelementptr i8, ptr %step14_r15_ptr, i64 0
  %step14_r15_raw0 = load i8, ptr %step14_r15_p0, align 1
  %step14_r15_wide0 = zext i8 %step14_r15_raw0 to i64
  %step14_r15_acc0 = or i64 0, %step14_r15_wide0
  %step14_r15_p1 = getelementptr i8, ptr %step14_r15_ptr, i64 1
  %step14_r15_raw1 = load i8, ptr %step14_r15_p1, align 1
  %step14_r15_wide1 = zext i8 %step14_r15_raw1 to i64
  %step14_r15_shift1 = shl i64 %step14_r15_wide1, 8
  %step14_r15_acc1 = or i64 %step14_r15_acc0, %step14_r15_shift1
  %step14_r15_p2 = getelementptr i8, ptr %step14_r15_ptr, i64 2
  %step14_r15_raw2 = load i8, ptr %step14_r15_p2, align 1
  %step14_r15_wide2 = zext i8 %step14_r15_raw2 to i64
  %step14_r15_shift2 = shl i64 %step14_r15_wide2, 16
  %step14_r15_acc2 = or i64 %step14_r15_acc1, %step14_r15_shift2
  %step14_r15_p3 = getelementptr i8, ptr %step14_r15_ptr, i64 3
  %step14_r15_raw3 = load i8, ptr %step14_r15_p3, align 1
  %step14_r15_wide3 = zext i8 %step14_r15_raw3 to i64
  %step14_r15_shift3 = shl i64 %step14_r15_wide3, 24
  %step14_r15_acc3 = or i64 %step14_r15_acc2, %step14_r15_shift3
  %step14_r15_p4 = getelementptr i8, ptr %step14_r15_ptr, i64 4
  %step14_r15_raw4 = load i8, ptr %step14_r15_p4, align 1
  %step14_r15_wide4 = zext i8 %step14_r15_raw4 to i64
  %step14_r15_shift4 = shl i64 %step14_r15_wide4, 32
  %step14_r15_acc4 = or i64 %step14_r15_acc3, %step14_r15_shift4
  %step14_r15_p5 = getelementptr i8, ptr %step14_r15_ptr, i64 5
  %step14_r15_raw5 = load i8, ptr %step14_r15_p5, align 1
  %step14_r15_wide5 = zext i8 %step14_r15_raw5 to i64
  %step14_r15_shift5 = shl i64 %step14_r15_wide5, 40
  %step14_r15_acc5 = or i64 %step14_r15_acc4, %step14_r15_shift5
  %step14_r15_p6 = getelementptr i8, ptr %step14_r15_ptr, i64 6
  %step14_r15_raw6 = load i8, ptr %step14_r15_p6, align 1
  %step14_r15_wide6 = zext i8 %step14_r15_raw6 to i64
  %step14_r15_shift6 = shl i64 %step14_r15_wide6, 48
  %step14_r15_acc6 = or i64 %step14_r15_acc5, %step14_r15_shift6
  %step14_r15_p7 = getelementptr i8, ptr %step14_r15_ptr, i64 7
  %step14_r15_raw7 = load i8, ptr %step14_r15_p7, align 1
  %step14_r15_wide7 = zext i8 %step14_r15_raw7 to i64
  %step14_r15_shift7 = shl i64 %step14_r15_wide7, 56
  %step14_r15 = or i64 %step14_r15_acc6, %step14_r15_shift7
  %step14_r16_ptr = getelementptr i8, ptr %frame, i64 217
  %step14_r16_p0 = getelementptr i8, ptr %step14_r16_ptr, i64 0
  %step14_r16_raw0 = load i8, ptr %step14_r16_p0, align 1
  %step14_r16_wide0 = zext i8 %step14_r16_raw0 to i64
  %step14_r16_acc0 = or i64 0, %step14_r16_wide0
  %step14_r16_p1 = getelementptr i8, ptr %step14_r16_ptr, i64 1
  %step14_r16_raw1 = load i8, ptr %step14_r16_p1, align 1
  %step14_r16_wide1 = zext i8 %step14_r16_raw1 to i64
  %step14_r16_shift1 = shl i64 %step14_r16_wide1, 8
  %step14_r16_acc1 = or i64 %step14_r16_acc0, %step14_r16_shift1
  %step14_r16_p2 = getelementptr i8, ptr %step14_r16_ptr, i64 2
  %step14_r16_raw2 = load i8, ptr %step14_r16_p2, align 1
  %step14_r16_wide2 = zext i8 %step14_r16_raw2 to i64
  %step14_r16_shift2 = shl i64 %step14_r16_wide2, 16
  %step14_r16_acc2 = or i64 %step14_r16_acc1, %step14_r16_shift2
  %step14_r16_p3 = getelementptr i8, ptr %step14_r16_ptr, i64 3
  %step14_r16_raw3 = load i8, ptr %step14_r16_p3, align 1
  %step14_r16_wide3 = zext i8 %step14_r16_raw3 to i64
  %step14_r16_shift3 = shl i64 %step14_r16_wide3, 24
  %step14_r16_acc3 = or i64 %step14_r16_acc2, %step14_r16_shift3
  %step14_r16_p4 = getelementptr i8, ptr %step14_r16_ptr, i64 4
  %step14_r16_raw4 = load i8, ptr %step14_r16_p4, align 1
  %step14_r16_wide4 = zext i8 %step14_r16_raw4 to i64
  %step14_r16_shift4 = shl i64 %step14_r16_wide4, 32
  %step14_r16_acc4 = or i64 %step14_r16_acc3, %step14_r16_shift4
  %step14_r16_p5 = getelementptr i8, ptr %step14_r16_ptr, i64 5
  %step14_r16_raw5 = load i8, ptr %step14_r16_p5, align 1
  %step14_r16_wide5 = zext i8 %step14_r16_raw5 to i64
  %step14_r16_shift5 = shl i64 %step14_r16_wide5, 40
  %step14_r16_acc5 = or i64 %step14_r16_acc4, %step14_r16_shift5
  %step14_r16_p6 = getelementptr i8, ptr %step14_r16_ptr, i64 6
  %step14_r16_raw6 = load i8, ptr %step14_r16_p6, align 1
  %step14_r16_wide6 = zext i8 %step14_r16_raw6 to i64
  %step14_r16_shift6 = shl i64 %step14_r16_wide6, 48
  %step14_r16_acc6 = or i64 %step14_r16_acc5, %step14_r16_shift6
  %step14_r16_p7 = getelementptr i8, ptr %step14_r16_ptr, i64 7
  %step14_r16_raw7 = load i8, ptr %step14_r16_p7, align 1
  %step14_r16_wide7 = zext i8 %step14_r16_raw7 to i64
  %step14_r16_shift7 = shl i64 %step14_r16_wide7, 56
  %step14_r16 = or i64 %step14_r16_acc6, %step14_r16_shift7
  %ntmp8 = icmp ne i64 %step14_r16, 0
  br i1 %ntmp8, label %nestedok9, label %actor_failure
nestedok9:
  %step14_r17 = urem i64 %step14_r15, %step14_r16
  %save14_r17_ptr = getelementptr i8, ptr %frame, i64 225
  %save14_r17_byte0 = trunc i64 %step14_r17 to i8
  %save14_r17_p0 = getelementptr i8, ptr %save14_r17_ptr, i64 0
  store i8 %save14_r17_byte0, ptr %save14_r17_p0, align 1
  %save14_r17_shift1 = lshr i64 %step14_r17, 8
  %save14_r17_byte1 = trunc i64 %save14_r17_shift1 to i8
  %save14_r17_p1 = getelementptr i8, ptr %save14_r17_ptr, i64 1
  store i8 %save14_r17_byte1, ptr %save14_r17_p1, align 1
  %save14_r17_shift2 = lshr i64 %step14_r17, 16
  %save14_r17_byte2 = trunc i64 %save14_r17_shift2 to i8
  %save14_r17_p2 = getelementptr i8, ptr %save14_r17_ptr, i64 2
  store i8 %save14_r17_byte2, ptr %save14_r17_p2, align 1
  %save14_r17_shift3 = lshr i64 %step14_r17, 24
  %save14_r17_byte3 = trunc i64 %save14_r17_shift3 to i8
  %save14_r17_p3 = getelementptr i8, ptr %save14_r17_ptr, i64 3
  store i8 %save14_r17_byte3, ptr %save14_r17_p3, align 1
  %save14_r17_shift4 = lshr i64 %step14_r17, 32
  %save14_r17_byte4 = trunc i64 %save14_r17_shift4 to i8
  %save14_r17_p4 = getelementptr i8, ptr %save14_r17_ptr, i64 4
  store i8 %save14_r17_byte4, ptr %save14_r17_p4, align 1
  %save14_r17_shift5 = lshr i64 %step14_r17, 40
  %save14_r17_byte5 = trunc i64 %save14_r17_shift5 to i8
  %save14_r17_p5 = getelementptr i8, ptr %save14_r17_ptr, i64 5
  store i8 %save14_r17_byte5, ptr %save14_r17_p5, align 1
  %save14_r17_shift6 = lshr i64 %step14_r17, 48
  %save14_r17_byte6 = trunc i64 %save14_r17_shift6 to i8
  %save14_r17_p6 = getelementptr i8, ptr %save14_r17_ptr, i64 6
  store i8 %save14_r17_byte6, ptr %save14_r17_p6, align 1
  %save14_r17_shift7 = lshr i64 %step14_r17, 56
  %save14_r17_byte7 = trunc i64 %save14_r17_shift7 to i8
  %save14_r17_p7 = getelementptr i8, ptr %save14_r17_ptr, i64 7
  store i8 %save14_r17_byte7, ptr %save14_r17_p7, align 1
  store i32 15, ptr %pc_ptr, align 1
  br label %dispatch
step15:
  %fuel15 = load i32, ptr %fuel, align 1
  %hasfuel15 = icmp ne i32 %fuel15, 0
  br i1 %hasfuel15, label %execute15, label %yield
execute15:
  %remaining15 = sub i32 %fuel15, 1
  store i32 %remaining15, ptr %fuel, align 1
  %step15_r18 = add i64 0, 4
  %save15_r18_ptr = getelementptr i8, ptr %frame, i64 233
  %save15_r18_byte0 = trunc i64 %step15_r18 to i8
  %save15_r18_p0 = getelementptr i8, ptr %save15_r18_ptr, i64 0
  store i8 %save15_r18_byte0, ptr %save15_r18_p0, align 1
  %save15_r18_shift1 = lshr i64 %step15_r18, 8
  %save15_r18_byte1 = trunc i64 %save15_r18_shift1 to i8
  %save15_r18_p1 = getelementptr i8, ptr %save15_r18_ptr, i64 1
  store i8 %save15_r18_byte1, ptr %save15_r18_p1, align 1
  %save15_r18_shift2 = lshr i64 %step15_r18, 16
  %save15_r18_byte2 = trunc i64 %save15_r18_shift2 to i8
  %save15_r18_p2 = getelementptr i8, ptr %save15_r18_ptr, i64 2
  store i8 %save15_r18_byte2, ptr %save15_r18_p2, align 1
  %save15_r18_shift3 = lshr i64 %step15_r18, 24
  %save15_r18_byte3 = trunc i64 %save15_r18_shift3 to i8
  %save15_r18_p3 = getelementptr i8, ptr %save15_r18_ptr, i64 3
  store i8 %save15_r18_byte3, ptr %save15_r18_p3, align 1
  %save15_r18_shift4 = lshr i64 %step15_r18, 32
  %save15_r18_byte4 = trunc i64 %save15_r18_shift4 to i8
  %save15_r18_p4 = getelementptr i8, ptr %save15_r18_ptr, i64 4
  store i8 %save15_r18_byte4, ptr %save15_r18_p4, align 1
  %save15_r18_shift5 = lshr i64 %step15_r18, 40
  %save15_r18_byte5 = trunc i64 %save15_r18_shift5 to i8
  %save15_r18_p5 = getelementptr i8, ptr %save15_r18_ptr, i64 5
  store i8 %save15_r18_byte5, ptr %save15_r18_p5, align 1
  %save15_r18_shift6 = lshr i64 %step15_r18, 48
  %save15_r18_byte6 = trunc i64 %save15_r18_shift6 to i8
  %save15_r18_p6 = getelementptr i8, ptr %save15_r18_ptr, i64 6
  store i8 %save15_r18_byte6, ptr %save15_r18_p6, align 1
  %save15_r18_shift7 = lshr i64 %step15_r18, 56
  %save15_r18_byte7 = trunc i64 %save15_r18_shift7 to i8
  %save15_r18_p7 = getelementptr i8, ptr %save15_r18_ptr, i64 7
  store i8 %save15_r18_byte7, ptr %save15_r18_p7, align 1
  store i32 16, ptr %pc_ptr, align 1
  br label %dispatch
step16:
  %fuel16 = load i32, ptr %fuel, align 1
  %hasfuel16 = icmp ne i32 %fuel16, 0
  br i1 %hasfuel16, label %execute16, label %yield
execute16:
  %remaining16 = sub i32 %fuel16, 1
  store i32 %remaining16, ptr %fuel, align 1
  %step16_r17_ptr = getelementptr i8, ptr %frame, i64 225
  %step16_r17_p0 = getelementptr i8, ptr %step16_r17_ptr, i64 0
  %step16_r17_raw0 = load i8, ptr %step16_r17_p0, align 1
  %step16_r17_wide0 = zext i8 %step16_r17_raw0 to i64
  %step16_r17_acc0 = or i64 0, %step16_r17_wide0
  %step16_r17_p1 = getelementptr i8, ptr %step16_r17_ptr, i64 1
  %step16_r17_raw1 = load i8, ptr %step16_r17_p1, align 1
  %step16_r17_wide1 = zext i8 %step16_r17_raw1 to i64
  %step16_r17_shift1 = shl i64 %step16_r17_wide1, 8
  %step16_r17_acc1 = or i64 %step16_r17_acc0, %step16_r17_shift1
  %step16_r17_p2 = getelementptr i8, ptr %step16_r17_ptr, i64 2
  %step16_r17_raw2 = load i8, ptr %step16_r17_p2, align 1
  %step16_r17_wide2 = zext i8 %step16_r17_raw2 to i64
  %step16_r17_shift2 = shl i64 %step16_r17_wide2, 16
  %step16_r17_acc2 = or i64 %step16_r17_acc1, %step16_r17_shift2
  %step16_r17_p3 = getelementptr i8, ptr %step16_r17_ptr, i64 3
  %step16_r17_raw3 = load i8, ptr %step16_r17_p3, align 1
  %step16_r17_wide3 = zext i8 %step16_r17_raw3 to i64
  %step16_r17_shift3 = shl i64 %step16_r17_wide3, 24
  %step16_r17_acc3 = or i64 %step16_r17_acc2, %step16_r17_shift3
  %step16_r17_p4 = getelementptr i8, ptr %step16_r17_ptr, i64 4
  %step16_r17_raw4 = load i8, ptr %step16_r17_p4, align 1
  %step16_r17_wide4 = zext i8 %step16_r17_raw4 to i64
  %step16_r17_shift4 = shl i64 %step16_r17_wide4, 32
  %step16_r17_acc4 = or i64 %step16_r17_acc3, %step16_r17_shift4
  %step16_r17_p5 = getelementptr i8, ptr %step16_r17_ptr, i64 5
  %step16_r17_raw5 = load i8, ptr %step16_r17_p5, align 1
  %step16_r17_wide5 = zext i8 %step16_r17_raw5 to i64
  %step16_r17_shift5 = shl i64 %step16_r17_wide5, 40
  %step16_r17_acc5 = or i64 %step16_r17_acc4, %step16_r17_shift5
  %step16_r17_p6 = getelementptr i8, ptr %step16_r17_ptr, i64 6
  %step16_r17_raw6 = load i8, ptr %step16_r17_p6, align 1
  %step16_r17_wide6 = zext i8 %step16_r17_raw6 to i64
  %step16_r17_shift6 = shl i64 %step16_r17_wide6, 48
  %step16_r17_acc6 = or i64 %step16_r17_acc5, %step16_r17_shift6
  %step16_r17_p7 = getelementptr i8, ptr %step16_r17_ptr, i64 7
  %step16_r17_raw7 = load i8, ptr %step16_r17_p7, align 1
  %step16_r17_wide7 = zext i8 %step16_r17_raw7 to i64
  %step16_r17_shift7 = shl i64 %step16_r17_wide7, 56
  %step16_r17 = or i64 %step16_r17_acc6, %step16_r17_shift7
  %step16_r18_ptr = getelementptr i8, ptr %frame, i64 233
  %step16_r18_p0 = getelementptr i8, ptr %step16_r18_ptr, i64 0
  %step16_r18_raw0 = load i8, ptr %step16_r18_p0, align 1
  %step16_r18_wide0 = zext i8 %step16_r18_raw0 to i64
  %step16_r18_acc0 = or i64 0, %step16_r18_wide0
  %step16_r18_p1 = getelementptr i8, ptr %step16_r18_ptr, i64 1
  %step16_r18_raw1 = load i8, ptr %step16_r18_p1, align 1
  %step16_r18_wide1 = zext i8 %step16_r18_raw1 to i64
  %step16_r18_shift1 = shl i64 %step16_r18_wide1, 8
  %step16_r18_acc1 = or i64 %step16_r18_acc0, %step16_r18_shift1
  %step16_r18_p2 = getelementptr i8, ptr %step16_r18_ptr, i64 2
  %step16_r18_raw2 = load i8, ptr %step16_r18_p2, align 1
  %step16_r18_wide2 = zext i8 %step16_r18_raw2 to i64
  %step16_r18_shift2 = shl i64 %step16_r18_wide2, 16
  %step16_r18_acc2 = or i64 %step16_r18_acc1, %step16_r18_shift2
  %step16_r18_p3 = getelementptr i8, ptr %step16_r18_ptr, i64 3
  %step16_r18_raw3 = load i8, ptr %step16_r18_p3, align 1
  %step16_r18_wide3 = zext i8 %step16_r18_raw3 to i64
  %step16_r18_shift3 = shl i64 %step16_r18_wide3, 24
  %step16_r18_acc3 = or i64 %step16_r18_acc2, %step16_r18_shift3
  %step16_r18_p4 = getelementptr i8, ptr %step16_r18_ptr, i64 4
  %step16_r18_raw4 = load i8, ptr %step16_r18_p4, align 1
  %step16_r18_wide4 = zext i8 %step16_r18_raw4 to i64
  %step16_r18_shift4 = shl i64 %step16_r18_wide4, 32
  %step16_r18_acc4 = or i64 %step16_r18_acc3, %step16_r18_shift4
  %step16_r18_p5 = getelementptr i8, ptr %step16_r18_ptr, i64 5
  %step16_r18_raw5 = load i8, ptr %step16_r18_p5, align 1
  %step16_r18_wide5 = zext i8 %step16_r18_raw5 to i64
  %step16_r18_shift5 = shl i64 %step16_r18_wide5, 40
  %step16_r18_acc5 = or i64 %step16_r18_acc4, %step16_r18_shift5
  %step16_r18_p6 = getelementptr i8, ptr %step16_r18_ptr, i64 6
  %step16_r18_raw6 = load i8, ptr %step16_r18_p6, align 1
  %step16_r18_wide6 = zext i8 %step16_r18_raw6 to i64
  %step16_r18_shift6 = shl i64 %step16_r18_wide6, 48
  %step16_r18_acc6 = or i64 %step16_r18_acc5, %step16_r18_shift6
  %step16_r18_p7 = getelementptr i8, ptr %step16_r18_ptr, i64 7
  %step16_r18_raw7 = load i8, ptr %step16_r18_p7, align 1
  %step16_r18_wide7 = zext i8 %step16_r18_raw7 to i64
  %step16_r18_shift7 = shl i64 %step16_r18_wide7, 56
  %step16_r18 = or i64 %step16_r18_acc6, %step16_r18_shift7
  %ntmp10 = icmp ne i64 %step16_r18, 0
  br i1 %ntmp10, label %nestedok11, label %actor_failure
nestedok11:
  %step16_r19 = urem i64 %step16_r17, %step16_r18
  %save16_r19_ptr = getelementptr i8, ptr %frame, i64 241
  %save16_r19_byte0 = trunc i64 %step16_r19 to i8
  %save16_r19_p0 = getelementptr i8, ptr %save16_r19_ptr, i64 0
  store i8 %save16_r19_byte0, ptr %save16_r19_p0, align 1
  %save16_r19_shift1 = lshr i64 %step16_r19, 8
  %save16_r19_byte1 = trunc i64 %save16_r19_shift1 to i8
  %save16_r19_p1 = getelementptr i8, ptr %save16_r19_ptr, i64 1
  store i8 %save16_r19_byte1, ptr %save16_r19_p1, align 1
  %save16_r19_shift2 = lshr i64 %step16_r19, 16
  %save16_r19_byte2 = trunc i64 %save16_r19_shift2 to i8
  %save16_r19_p2 = getelementptr i8, ptr %save16_r19_ptr, i64 2
  store i8 %save16_r19_byte2, ptr %save16_r19_p2, align 1
  %save16_r19_shift3 = lshr i64 %step16_r19, 24
  %save16_r19_byte3 = trunc i64 %save16_r19_shift3 to i8
  %save16_r19_p3 = getelementptr i8, ptr %save16_r19_ptr, i64 3
  store i8 %save16_r19_byte3, ptr %save16_r19_p3, align 1
  %save16_r19_shift4 = lshr i64 %step16_r19, 32
  %save16_r19_byte4 = trunc i64 %save16_r19_shift4 to i8
  %save16_r19_p4 = getelementptr i8, ptr %save16_r19_ptr, i64 4
  store i8 %save16_r19_byte4, ptr %save16_r19_p4, align 1
  %save16_r19_shift5 = lshr i64 %step16_r19, 40
  %save16_r19_byte5 = trunc i64 %save16_r19_shift5 to i8
  %save16_r19_p5 = getelementptr i8, ptr %save16_r19_ptr, i64 5
  store i8 %save16_r19_byte5, ptr %save16_r19_p5, align 1
  %save16_r19_shift6 = lshr i64 %step16_r19, 48
  %save16_r19_byte6 = trunc i64 %save16_r19_shift6 to i8
  %save16_r19_p6 = getelementptr i8, ptr %save16_r19_ptr, i64 6
  store i8 %save16_r19_byte6, ptr %save16_r19_p6, align 1
  %save16_r19_shift7 = lshr i64 %step16_r19, 56
  %save16_r19_byte7 = trunc i64 %save16_r19_shift7 to i8
  %save16_r19_p7 = getelementptr i8, ptr %save16_r19_ptr, i64 7
  store i8 %save16_r19_byte7, ptr %save16_r19_p7, align 1
  store i32 17, ptr %pc_ptr, align 1
  br label %dispatch
step17:
  %fuel17 = load i32, ptr %fuel, align 1
  %hasfuel17 = icmp ne i32 %fuel17, 0
  br i1 %hasfuel17, label %execute17, label %yield
execute17:
  %remaining17 = sub i32 %fuel17, 1
  store i32 %remaining17, ptr %fuel, align 1
  %step17_r20 = add i64 0, 0
  %save17_r20_ptr = getelementptr i8, ptr %frame, i64 249
  %save17_r20_byte0 = trunc i64 %step17_r20 to i8
  %save17_r20_p0 = getelementptr i8, ptr %save17_r20_ptr, i64 0
  store i8 %save17_r20_byte0, ptr %save17_r20_p0, align 1
  %save17_r20_shift1 = lshr i64 %step17_r20, 8
  %save17_r20_byte1 = trunc i64 %save17_r20_shift1 to i8
  %save17_r20_p1 = getelementptr i8, ptr %save17_r20_ptr, i64 1
  store i8 %save17_r20_byte1, ptr %save17_r20_p1, align 1
  %save17_r20_shift2 = lshr i64 %step17_r20, 16
  %save17_r20_byte2 = trunc i64 %save17_r20_shift2 to i8
  %save17_r20_p2 = getelementptr i8, ptr %save17_r20_ptr, i64 2
  store i8 %save17_r20_byte2, ptr %save17_r20_p2, align 1
  %save17_r20_shift3 = lshr i64 %step17_r20, 24
  %save17_r20_byte3 = trunc i64 %save17_r20_shift3 to i8
  %save17_r20_p3 = getelementptr i8, ptr %save17_r20_ptr, i64 3
  store i8 %save17_r20_byte3, ptr %save17_r20_p3, align 1
  %save17_r20_shift4 = lshr i64 %step17_r20, 32
  %save17_r20_byte4 = trunc i64 %save17_r20_shift4 to i8
  %save17_r20_p4 = getelementptr i8, ptr %save17_r20_ptr, i64 4
  store i8 %save17_r20_byte4, ptr %save17_r20_p4, align 1
  %save17_r20_shift5 = lshr i64 %step17_r20, 40
  %save17_r20_byte5 = trunc i64 %save17_r20_shift5 to i8
  %save17_r20_p5 = getelementptr i8, ptr %save17_r20_ptr, i64 5
  store i8 %save17_r20_byte5, ptr %save17_r20_p5, align 1
  %save17_r20_shift6 = lshr i64 %step17_r20, 48
  %save17_r20_byte6 = trunc i64 %save17_r20_shift6 to i8
  %save17_r20_p6 = getelementptr i8, ptr %save17_r20_ptr, i64 6
  store i8 %save17_r20_byte6, ptr %save17_r20_p6, align 1
  %save17_r20_shift7 = lshr i64 %step17_r20, 56
  %save17_r20_byte7 = trunc i64 %save17_r20_shift7 to i8
  %save17_r20_p7 = getelementptr i8, ptr %save17_r20_ptr, i64 7
  store i8 %save17_r20_byte7, ptr %save17_r20_p7, align 1
  store i32 18, ptr %pc_ptr, align 1
  br label %dispatch
step18:
  %fuel18 = load i32, ptr %fuel, align 1
  %hasfuel18 = icmp ne i32 %fuel18, 0
  br i1 %hasfuel18, label %execute18, label %yield
execute18:
  %remaining18 = sub i32 %fuel18, 1
  store i32 %remaining18, ptr %fuel, align 1
  %step18_r19_ptr = getelementptr i8, ptr %frame, i64 241
  %step18_r19_p0 = getelementptr i8, ptr %step18_r19_ptr, i64 0
  %step18_r19_raw0 = load i8, ptr %step18_r19_p0, align 1
  %step18_r19_wide0 = zext i8 %step18_r19_raw0 to i64
  %step18_r19_acc0 = or i64 0, %step18_r19_wide0
  %step18_r19_p1 = getelementptr i8, ptr %step18_r19_ptr, i64 1
  %step18_r19_raw1 = load i8, ptr %step18_r19_p1, align 1
  %step18_r19_wide1 = zext i8 %step18_r19_raw1 to i64
  %step18_r19_shift1 = shl i64 %step18_r19_wide1, 8
  %step18_r19_acc1 = or i64 %step18_r19_acc0, %step18_r19_shift1
  %step18_r19_p2 = getelementptr i8, ptr %step18_r19_ptr, i64 2
  %step18_r19_raw2 = load i8, ptr %step18_r19_p2, align 1
  %step18_r19_wide2 = zext i8 %step18_r19_raw2 to i64
  %step18_r19_shift2 = shl i64 %step18_r19_wide2, 16
  %step18_r19_acc2 = or i64 %step18_r19_acc1, %step18_r19_shift2
  %step18_r19_p3 = getelementptr i8, ptr %step18_r19_ptr, i64 3
  %step18_r19_raw3 = load i8, ptr %step18_r19_p3, align 1
  %step18_r19_wide3 = zext i8 %step18_r19_raw3 to i64
  %step18_r19_shift3 = shl i64 %step18_r19_wide3, 24
  %step18_r19_acc3 = or i64 %step18_r19_acc2, %step18_r19_shift3
  %step18_r19_p4 = getelementptr i8, ptr %step18_r19_ptr, i64 4
  %step18_r19_raw4 = load i8, ptr %step18_r19_p4, align 1
  %step18_r19_wide4 = zext i8 %step18_r19_raw4 to i64
  %step18_r19_shift4 = shl i64 %step18_r19_wide4, 32
  %step18_r19_acc4 = or i64 %step18_r19_acc3, %step18_r19_shift4
  %step18_r19_p5 = getelementptr i8, ptr %step18_r19_ptr, i64 5
  %step18_r19_raw5 = load i8, ptr %step18_r19_p5, align 1
  %step18_r19_wide5 = zext i8 %step18_r19_raw5 to i64
  %step18_r19_shift5 = shl i64 %step18_r19_wide5, 40
  %step18_r19_acc5 = or i64 %step18_r19_acc4, %step18_r19_shift5
  %step18_r19_p6 = getelementptr i8, ptr %step18_r19_ptr, i64 6
  %step18_r19_raw6 = load i8, ptr %step18_r19_p6, align 1
  %step18_r19_wide6 = zext i8 %step18_r19_raw6 to i64
  %step18_r19_shift6 = shl i64 %step18_r19_wide6, 48
  %step18_r19_acc6 = or i64 %step18_r19_acc5, %step18_r19_shift6
  %step18_r19_p7 = getelementptr i8, ptr %step18_r19_ptr, i64 7
  %step18_r19_raw7 = load i8, ptr %step18_r19_p7, align 1
  %step18_r19_wide7 = zext i8 %step18_r19_raw7 to i64
  %step18_r19_shift7 = shl i64 %step18_r19_wide7, 56
  %step18_r19 = or i64 %step18_r19_acc6, %step18_r19_shift7
  %step18_r20_ptr = getelementptr i8, ptr %frame, i64 249
  %step18_r20_p0 = getelementptr i8, ptr %step18_r20_ptr, i64 0
  %step18_r20_raw0 = load i8, ptr %step18_r20_p0, align 1
  %step18_r20_wide0 = zext i8 %step18_r20_raw0 to i64
  %step18_r20_acc0 = or i64 0, %step18_r20_wide0
  %step18_r20_p1 = getelementptr i8, ptr %step18_r20_ptr, i64 1
  %step18_r20_raw1 = load i8, ptr %step18_r20_p1, align 1
  %step18_r20_wide1 = zext i8 %step18_r20_raw1 to i64
  %step18_r20_shift1 = shl i64 %step18_r20_wide1, 8
  %step18_r20_acc1 = or i64 %step18_r20_acc0, %step18_r20_shift1
  %step18_r20_p2 = getelementptr i8, ptr %step18_r20_ptr, i64 2
  %step18_r20_raw2 = load i8, ptr %step18_r20_p2, align 1
  %step18_r20_wide2 = zext i8 %step18_r20_raw2 to i64
  %step18_r20_shift2 = shl i64 %step18_r20_wide2, 16
  %step18_r20_acc2 = or i64 %step18_r20_acc1, %step18_r20_shift2
  %step18_r20_p3 = getelementptr i8, ptr %step18_r20_ptr, i64 3
  %step18_r20_raw3 = load i8, ptr %step18_r20_p3, align 1
  %step18_r20_wide3 = zext i8 %step18_r20_raw3 to i64
  %step18_r20_shift3 = shl i64 %step18_r20_wide3, 24
  %step18_r20_acc3 = or i64 %step18_r20_acc2, %step18_r20_shift3
  %step18_r20_p4 = getelementptr i8, ptr %step18_r20_ptr, i64 4
  %step18_r20_raw4 = load i8, ptr %step18_r20_p4, align 1
  %step18_r20_wide4 = zext i8 %step18_r20_raw4 to i64
  %step18_r20_shift4 = shl i64 %step18_r20_wide4, 32
  %step18_r20_acc4 = or i64 %step18_r20_acc3, %step18_r20_shift4
  %step18_r20_p5 = getelementptr i8, ptr %step18_r20_ptr, i64 5
  %step18_r20_raw5 = load i8, ptr %step18_r20_p5, align 1
  %step18_r20_wide5 = zext i8 %step18_r20_raw5 to i64
  %step18_r20_shift5 = shl i64 %step18_r20_wide5, 40
  %step18_r20_acc5 = or i64 %step18_r20_acc4, %step18_r20_shift5
  %step18_r20_p6 = getelementptr i8, ptr %step18_r20_ptr, i64 6
  %step18_r20_raw6 = load i8, ptr %step18_r20_p6, align 1
  %step18_r20_wide6 = zext i8 %step18_r20_raw6 to i64
  %step18_r20_shift6 = shl i64 %step18_r20_wide6, 48
  %step18_r20_acc6 = or i64 %step18_r20_acc5, %step18_r20_shift6
  %step18_r20_p7 = getelementptr i8, ptr %step18_r20_ptr, i64 7
  %step18_r20_raw7 = load i8, ptr %step18_r20_p7, align 1
  %step18_r20_wide7 = zext i8 %step18_r20_raw7 to i64
  %step18_r20_shift7 = shl i64 %step18_r20_wide7, 56
  %step18_r20 = or i64 %step18_r20_acc6, %step18_r20_shift7
  %step18_r21 = icmp eq i64 %step18_r19, %step18_r20
  %save18_r21_ptr = getelementptr i8, ptr %frame, i64 257
  %save18_r21_byte = zext i1 %step18_r21 to i8
  store i8 %save18_r21_byte, ptr %save18_r21_ptr, align 1
  store i32 19, ptr %pc_ptr, align 1
  br label %dispatch
step19:
  %fuel19 = load i32, ptr %fuel, align 1
  %hasfuel19 = icmp ne i32 %fuel19, 0
  br i1 %hasfuel19, label %execute19, label %yield
execute19:
  %remaining19 = sub i32 %fuel19, 1
  store i32 %remaining19, ptr %fuel, align 1
  %branch19_ptr = getelementptr i8, ptr %frame, i64 257
  %branch19_byte = load i8, ptr %branch19_ptr, align 1
  %branch19_valid = icmp ule i8 %branch19_byte, 1
  br i1 %branch19_valid, label %branch19_step19_good, label %actor_failure
branch19_step19_good:
  %branch19 = icmp eq i8 %branch19_byte, 1
  store i32 2, ptr %pred_ptr, align 1
  %nextpc19 = select i1 %branch19, i32 24, i32 26
  store i32 %nextpc19, ptr %pc_ptr, align 1
  br label %dispatch
step20:
  %fuel20 = load i32, ptr %fuel, align 1
  %hasfuel20 = icmp ne i32 %fuel20, 0
  br i1 %hasfuel20, label %execute20, label %yield
execute20:
  %remaining20 = sub i32 %fuel20, 1
  store i32 %remaining20, ptr %fuel, align 1
  store i32 21, ptr %pc_ptr, align 1
  br label %dispatch
step21:
  %fuel21 = load i32, ptr %fuel, align 1
  %hasfuel21 = icmp ne i32 %fuel21, 0
  br i1 %hasfuel21, label %execute21, label %yield
execute21:
  %remaining21 = sub i32 %fuel21, 1
  store i32 %remaining21, ptr %fuel, align 1
  %step21_r36 = add i64 0, 1
  %save21_r36_ptr = getelementptr i8, ptr %frame, i64 356
  %save21_r36_byte0 = trunc i64 %step21_r36 to i8
  %save21_r36_p0 = getelementptr i8, ptr %save21_r36_ptr, i64 0
  store i8 %save21_r36_byte0, ptr %save21_r36_p0, align 1
  %save21_r36_shift1 = lshr i64 %step21_r36, 8
  %save21_r36_byte1 = trunc i64 %save21_r36_shift1 to i8
  %save21_r36_p1 = getelementptr i8, ptr %save21_r36_ptr, i64 1
  store i8 %save21_r36_byte1, ptr %save21_r36_p1, align 1
  %save21_r36_shift2 = lshr i64 %step21_r36, 16
  %save21_r36_byte2 = trunc i64 %save21_r36_shift2 to i8
  %save21_r36_p2 = getelementptr i8, ptr %save21_r36_ptr, i64 2
  store i8 %save21_r36_byte2, ptr %save21_r36_p2, align 1
  %save21_r36_shift3 = lshr i64 %step21_r36, 24
  %save21_r36_byte3 = trunc i64 %save21_r36_shift3 to i8
  %save21_r36_p3 = getelementptr i8, ptr %save21_r36_ptr, i64 3
  store i8 %save21_r36_byte3, ptr %save21_r36_p3, align 1
  %save21_r36_shift4 = lshr i64 %step21_r36, 32
  %save21_r36_byte4 = trunc i64 %save21_r36_shift4 to i8
  %save21_r36_p4 = getelementptr i8, ptr %save21_r36_ptr, i64 4
  store i8 %save21_r36_byte4, ptr %save21_r36_p4, align 1
  %save21_r36_shift5 = lshr i64 %step21_r36, 40
  %save21_r36_byte5 = trunc i64 %save21_r36_shift5 to i8
  %save21_r36_p5 = getelementptr i8, ptr %save21_r36_ptr, i64 5
  store i8 %save21_r36_byte5, ptr %save21_r36_p5, align 1
  %save21_r36_shift6 = lshr i64 %step21_r36, 48
  %save21_r36_byte6 = trunc i64 %save21_r36_shift6 to i8
  %save21_r36_p6 = getelementptr i8, ptr %save21_r36_ptr, i64 6
  store i8 %save21_r36_byte6, ptr %save21_r36_p6, align 1
  %save21_r36_shift7 = lshr i64 %step21_r36, 56
  %save21_r36_byte7 = trunc i64 %save21_r36_shift7 to i8
  %save21_r36_p7 = getelementptr i8, ptr %save21_r36_ptr, i64 7
  store i8 %save21_r36_byte7, ptr %save21_r36_p7, align 1
  store i32 22, ptr %pc_ptr, align 1
  br label %dispatch
step22:
  %fuel22 = load i32, ptr %fuel, align 1
  %hasfuel22 = icmp ne i32 %fuel22, 0
  br i1 %hasfuel22, label %execute22, label %yield
execute22:
  %remaining22 = sub i32 %fuel22, 1
  store i32 %remaining22, ptr %fuel, align 1
  %step22_r5_ptr = getelementptr i8, ptr %frame, i64 136
  %step22_r5_p0 = getelementptr i8, ptr %step22_r5_ptr, i64 0
  %step22_r5_raw0 = load i8, ptr %step22_r5_p0, align 1
  %step22_r5_wide0 = zext i8 %step22_r5_raw0 to i64
  %step22_r5_acc0 = or i64 0, %step22_r5_wide0
  %step22_r5_p1 = getelementptr i8, ptr %step22_r5_ptr, i64 1
  %step22_r5_raw1 = load i8, ptr %step22_r5_p1, align 1
  %step22_r5_wide1 = zext i8 %step22_r5_raw1 to i64
  %step22_r5_shift1 = shl i64 %step22_r5_wide1, 8
  %step22_r5_acc1 = or i64 %step22_r5_acc0, %step22_r5_shift1
  %step22_r5_p2 = getelementptr i8, ptr %step22_r5_ptr, i64 2
  %step22_r5_raw2 = load i8, ptr %step22_r5_p2, align 1
  %step22_r5_wide2 = zext i8 %step22_r5_raw2 to i64
  %step22_r5_shift2 = shl i64 %step22_r5_wide2, 16
  %step22_r5_acc2 = or i64 %step22_r5_acc1, %step22_r5_shift2
  %step22_r5_p3 = getelementptr i8, ptr %step22_r5_ptr, i64 3
  %step22_r5_raw3 = load i8, ptr %step22_r5_p3, align 1
  %step22_r5_wide3 = zext i8 %step22_r5_raw3 to i64
  %step22_r5_shift3 = shl i64 %step22_r5_wide3, 24
  %step22_r5_acc3 = or i64 %step22_r5_acc2, %step22_r5_shift3
  %step22_r5_p4 = getelementptr i8, ptr %step22_r5_ptr, i64 4
  %step22_r5_raw4 = load i8, ptr %step22_r5_p4, align 1
  %step22_r5_wide4 = zext i8 %step22_r5_raw4 to i64
  %step22_r5_shift4 = shl i64 %step22_r5_wide4, 32
  %step22_r5_acc4 = or i64 %step22_r5_acc3, %step22_r5_shift4
  %step22_r5_p5 = getelementptr i8, ptr %step22_r5_ptr, i64 5
  %step22_r5_raw5 = load i8, ptr %step22_r5_p5, align 1
  %step22_r5_wide5 = zext i8 %step22_r5_raw5 to i64
  %step22_r5_shift5 = shl i64 %step22_r5_wide5, 40
  %step22_r5_acc5 = or i64 %step22_r5_acc4, %step22_r5_shift5
  %step22_r5_p6 = getelementptr i8, ptr %step22_r5_ptr, i64 6
  %step22_r5_raw6 = load i8, ptr %step22_r5_p6, align 1
  %step22_r5_wide6 = zext i8 %step22_r5_raw6 to i64
  %step22_r5_shift6 = shl i64 %step22_r5_wide6, 48
  %step22_r5_acc6 = or i64 %step22_r5_acc5, %step22_r5_shift6
  %step22_r5_p7 = getelementptr i8, ptr %step22_r5_ptr, i64 7
  %step22_r5_raw7 = load i8, ptr %step22_r5_p7, align 1
  %step22_r5_wide7 = zext i8 %step22_r5_raw7 to i64
  %step22_r5_shift7 = shl i64 %step22_r5_wide7, 56
  %step22_r5 = or i64 %step22_r5_acc6, %step22_r5_shift7
  %step22_r36_ptr = getelementptr i8, ptr %frame, i64 356
  %step22_r36_p0 = getelementptr i8, ptr %step22_r36_ptr, i64 0
  %step22_r36_raw0 = load i8, ptr %step22_r36_p0, align 1
  %step22_r36_wide0 = zext i8 %step22_r36_raw0 to i64
  %step22_r36_acc0 = or i64 0, %step22_r36_wide0
  %step22_r36_p1 = getelementptr i8, ptr %step22_r36_ptr, i64 1
  %step22_r36_raw1 = load i8, ptr %step22_r36_p1, align 1
  %step22_r36_wide1 = zext i8 %step22_r36_raw1 to i64
  %step22_r36_shift1 = shl i64 %step22_r36_wide1, 8
  %step22_r36_acc1 = or i64 %step22_r36_acc0, %step22_r36_shift1
  %step22_r36_p2 = getelementptr i8, ptr %step22_r36_ptr, i64 2
  %step22_r36_raw2 = load i8, ptr %step22_r36_p2, align 1
  %step22_r36_wide2 = zext i8 %step22_r36_raw2 to i64
  %step22_r36_shift2 = shl i64 %step22_r36_wide2, 16
  %step22_r36_acc2 = or i64 %step22_r36_acc1, %step22_r36_shift2
  %step22_r36_p3 = getelementptr i8, ptr %step22_r36_ptr, i64 3
  %step22_r36_raw3 = load i8, ptr %step22_r36_p3, align 1
  %step22_r36_wide3 = zext i8 %step22_r36_raw3 to i64
  %step22_r36_shift3 = shl i64 %step22_r36_wide3, 24
  %step22_r36_acc3 = or i64 %step22_r36_acc2, %step22_r36_shift3
  %step22_r36_p4 = getelementptr i8, ptr %step22_r36_ptr, i64 4
  %step22_r36_raw4 = load i8, ptr %step22_r36_p4, align 1
  %step22_r36_wide4 = zext i8 %step22_r36_raw4 to i64
  %step22_r36_shift4 = shl i64 %step22_r36_wide4, 32
  %step22_r36_acc4 = or i64 %step22_r36_acc3, %step22_r36_shift4
  %step22_r36_p5 = getelementptr i8, ptr %step22_r36_ptr, i64 5
  %step22_r36_raw5 = load i8, ptr %step22_r36_p5, align 1
  %step22_r36_wide5 = zext i8 %step22_r36_raw5 to i64
  %step22_r36_shift5 = shl i64 %step22_r36_wide5, 40
  %step22_r36_acc5 = or i64 %step22_r36_acc4, %step22_r36_shift5
  %step22_r36_p6 = getelementptr i8, ptr %step22_r36_ptr, i64 6
  %step22_r36_raw6 = load i8, ptr %step22_r36_p6, align 1
  %step22_r36_wide6 = zext i8 %step22_r36_raw6 to i64
  %step22_r36_shift6 = shl i64 %step22_r36_wide6, 48
  %step22_r36_acc6 = or i64 %step22_r36_acc5, %step22_r36_shift6
  %step22_r36_p7 = getelementptr i8, ptr %step22_r36_ptr, i64 7
  %step22_r36_raw7 = load i8, ptr %step22_r36_p7, align 1
  %step22_r36_wide7 = zext i8 %step22_r36_raw7 to i64
  %step22_r36_shift7 = shl i64 %step22_r36_wide7, 56
  %step22_r36 = or i64 %step22_r36_acc6, %step22_r36_shift7
  %ntmp12 = call { i64, i1 } @llvm.uadd.with.overflow.i64(i64 %step22_r5, i64 %step22_r36)
  %step22_r37 = extractvalue { i64, i1 } %ntmp12, 0
  %ntmp13 = extractvalue { i64, i1 } %ntmp12, 1
  %ntmp14 = xor i1 %ntmp13, true
  br i1 %ntmp14, label %nestedok15, label %actor_failure
nestedok15:
  %save22_r37_ptr = getelementptr i8, ptr %frame, i64 364
  %save22_r37_byte0 = trunc i64 %step22_r37 to i8
  %save22_r37_p0 = getelementptr i8, ptr %save22_r37_ptr, i64 0
  store i8 %save22_r37_byte0, ptr %save22_r37_p0, align 1
  %save22_r37_shift1 = lshr i64 %step22_r37, 8
  %save22_r37_byte1 = trunc i64 %save22_r37_shift1 to i8
  %save22_r37_p1 = getelementptr i8, ptr %save22_r37_ptr, i64 1
  store i8 %save22_r37_byte1, ptr %save22_r37_p1, align 1
  %save22_r37_shift2 = lshr i64 %step22_r37, 16
  %save22_r37_byte2 = trunc i64 %save22_r37_shift2 to i8
  %save22_r37_p2 = getelementptr i8, ptr %save22_r37_ptr, i64 2
  store i8 %save22_r37_byte2, ptr %save22_r37_p2, align 1
  %save22_r37_shift3 = lshr i64 %step22_r37, 24
  %save22_r37_byte3 = trunc i64 %save22_r37_shift3 to i8
  %save22_r37_p3 = getelementptr i8, ptr %save22_r37_ptr, i64 3
  store i8 %save22_r37_byte3, ptr %save22_r37_p3, align 1
  %save22_r37_shift4 = lshr i64 %step22_r37, 32
  %save22_r37_byte4 = trunc i64 %save22_r37_shift4 to i8
  %save22_r37_p4 = getelementptr i8, ptr %save22_r37_ptr, i64 4
  store i8 %save22_r37_byte4, ptr %save22_r37_p4, align 1
  %save22_r37_shift5 = lshr i64 %step22_r37, 40
  %save22_r37_byte5 = trunc i64 %save22_r37_shift5 to i8
  %save22_r37_p5 = getelementptr i8, ptr %save22_r37_ptr, i64 5
  store i8 %save22_r37_byte5, ptr %save22_r37_p5, align 1
  %save22_r37_shift6 = lshr i64 %step22_r37, 48
  %save22_r37_byte6 = trunc i64 %save22_r37_shift6 to i8
  %save22_r37_p6 = getelementptr i8, ptr %save22_r37_ptr, i64 6
  store i8 %save22_r37_byte6, ptr %save22_r37_p6, align 1
  %save22_r37_shift7 = lshr i64 %step22_r37, 56
  %save22_r37_byte7 = trunc i64 %save22_r37_shift7 to i8
  %save22_r37_p7 = getelementptr i8, ptr %save22_r37_ptr, i64 7
  store i8 %save22_r37_byte7, ptr %save22_r37_p7, align 1
  store i32 23, ptr %pc_ptr, align 1
  br label %dispatch
step23:
  %fuel23 = load i32, ptr %fuel, align 1
  %hasfuel23 = icmp ne i32 %fuel23, 0
  br i1 %hasfuel23, label %execute23, label %yield
execute23:
  %remaining23 = sub i32 %fuel23, 1
  store i32 %remaining23, ptr %fuel, align 1
  %exit23_0_r9_ptr = getelementptr i8, ptr %frame, i64 168
  %exit23_0_r9_p0 = getelementptr i8, ptr %exit23_0_r9_ptr, i64 0
  %exit23_0_r9_raw0 = load i8, ptr %exit23_0_r9_p0, align 1
  %exit23_0_r9_wide0 = zext i8 %exit23_0_r9_raw0 to i64
  %exit23_0_r9_acc0 = or i64 0, %exit23_0_r9_wide0
  %exit23_0_r9_p1 = getelementptr i8, ptr %exit23_0_r9_ptr, i64 1
  %exit23_0_r9_raw1 = load i8, ptr %exit23_0_r9_p1, align 1
  %exit23_0_r9_wide1 = zext i8 %exit23_0_r9_raw1 to i64
  %exit23_0_r9_shift1 = shl i64 %exit23_0_r9_wide1, 8
  %exit23_0_r9_acc1 = or i64 %exit23_0_r9_acc0, %exit23_0_r9_shift1
  %exit23_0_r9_p2 = getelementptr i8, ptr %exit23_0_r9_ptr, i64 2
  %exit23_0_r9_raw2 = load i8, ptr %exit23_0_r9_p2, align 1
  %exit23_0_r9_wide2 = zext i8 %exit23_0_r9_raw2 to i64
  %exit23_0_r9_shift2 = shl i64 %exit23_0_r9_wide2, 16
  %exit23_0_r9_acc2 = or i64 %exit23_0_r9_acc1, %exit23_0_r9_shift2
  %exit23_0_r9_p3 = getelementptr i8, ptr %exit23_0_r9_ptr, i64 3
  %exit23_0_r9_raw3 = load i8, ptr %exit23_0_r9_p3, align 1
  %exit23_0_r9_wide3 = zext i8 %exit23_0_r9_raw3 to i64
  %exit23_0_r9_shift3 = shl i64 %exit23_0_r9_wide3, 24
  %exit23_0_r9_acc3 = or i64 %exit23_0_r9_acc2, %exit23_0_r9_shift3
  %exit23_0_r9_p4 = getelementptr i8, ptr %exit23_0_r9_ptr, i64 4
  %exit23_0_r9_raw4 = load i8, ptr %exit23_0_r9_p4, align 1
  %exit23_0_r9_wide4 = zext i8 %exit23_0_r9_raw4 to i64
  %exit23_0_r9_shift4 = shl i64 %exit23_0_r9_wide4, 32
  %exit23_0_r9_acc4 = or i64 %exit23_0_r9_acc3, %exit23_0_r9_shift4
  %exit23_0_r9_p5 = getelementptr i8, ptr %exit23_0_r9_ptr, i64 5
  %exit23_0_r9_raw5 = load i8, ptr %exit23_0_r9_p5, align 1
  %exit23_0_r9_wide5 = zext i8 %exit23_0_r9_raw5 to i64
  %exit23_0_r9_shift5 = shl i64 %exit23_0_r9_wide5, 40
  %exit23_0_r9_acc5 = or i64 %exit23_0_r9_acc4, %exit23_0_r9_shift5
  %exit23_0_r9_p6 = getelementptr i8, ptr %exit23_0_r9_ptr, i64 6
  %exit23_0_r9_raw6 = load i8, ptr %exit23_0_r9_p6, align 1
  %exit23_0_r9_wide6 = zext i8 %exit23_0_r9_raw6 to i64
  %exit23_0_r9_shift6 = shl i64 %exit23_0_r9_wide6, 48
  %exit23_0_r9_acc6 = or i64 %exit23_0_r9_acc5, %exit23_0_r9_shift6
  %exit23_0_r9_p7 = getelementptr i8, ptr %exit23_0_r9_ptr, i64 7
  %exit23_0_r9_raw7 = load i8, ptr %exit23_0_r9_p7, align 1
  %exit23_0_r9_wide7 = zext i8 %exit23_0_r9_raw7 to i64
  %exit23_0_r9_shift7 = shl i64 %exit23_0_r9_wide7, 56
  %exit23_0_r9 = or i64 %exit23_0_r9_acc6, %exit23_0_r9_shift7
  %exit23_out0_ptr = getelementptr i8, ptr %frame, i64 372
  %exit23_out0_byte0 = trunc i64 %exit23_0_r9 to i8
  %exit23_out0_p0 = getelementptr i8, ptr %exit23_out0_ptr, i64 0
  store i8 %exit23_out0_byte0, ptr %exit23_out0_p0, align 1
  %exit23_out0_shift1 = lshr i64 %exit23_0_r9, 8
  %exit23_out0_byte1 = trunc i64 %exit23_out0_shift1 to i8
  %exit23_out0_p1 = getelementptr i8, ptr %exit23_out0_ptr, i64 1
  store i8 %exit23_out0_byte1, ptr %exit23_out0_p1, align 1
  %exit23_out0_shift2 = lshr i64 %exit23_0_r9, 16
  %exit23_out0_byte2 = trunc i64 %exit23_out0_shift2 to i8
  %exit23_out0_p2 = getelementptr i8, ptr %exit23_out0_ptr, i64 2
  store i8 %exit23_out0_byte2, ptr %exit23_out0_p2, align 1
  %exit23_out0_shift3 = lshr i64 %exit23_0_r9, 24
  %exit23_out0_byte3 = trunc i64 %exit23_out0_shift3 to i8
  %exit23_out0_p3 = getelementptr i8, ptr %exit23_out0_ptr, i64 3
  store i8 %exit23_out0_byte3, ptr %exit23_out0_p3, align 1
  %exit23_out0_shift4 = lshr i64 %exit23_0_r9, 32
  %exit23_out0_byte4 = trunc i64 %exit23_out0_shift4 to i8
  %exit23_out0_p4 = getelementptr i8, ptr %exit23_out0_ptr, i64 4
  store i8 %exit23_out0_byte4, ptr %exit23_out0_p4, align 1
  %exit23_out0_shift5 = lshr i64 %exit23_0_r9, 40
  %exit23_out0_byte5 = trunc i64 %exit23_out0_shift5 to i8
  %exit23_out0_p5 = getelementptr i8, ptr %exit23_out0_ptr, i64 5
  store i8 %exit23_out0_byte5, ptr %exit23_out0_p5, align 1
  %exit23_out0_shift6 = lshr i64 %exit23_0_r9, 48
  %exit23_out0_byte6 = trunc i64 %exit23_out0_shift6 to i8
  %exit23_out0_p6 = getelementptr i8, ptr %exit23_out0_ptr, i64 6
  store i8 %exit23_out0_byte6, ptr %exit23_out0_p6, align 1
  %exit23_out0_shift7 = lshr i64 %exit23_0_r9, 56
  %exit23_out0_byte7 = trunc i64 %exit23_out0_shift7 to i8
  %exit23_out0_p7 = getelementptr i8, ptr %exit23_out0_ptr, i64 7
  store i8 %exit23_out0_byte7, ptr %exit23_out0_p7, align 1
  %exit23_1_r37_ptr = getelementptr i8, ptr %frame, i64 364
  %exit23_1_r37_p0 = getelementptr i8, ptr %exit23_1_r37_ptr, i64 0
  %exit23_1_r37_raw0 = load i8, ptr %exit23_1_r37_p0, align 1
  %exit23_1_r37_wide0 = zext i8 %exit23_1_r37_raw0 to i64
  %exit23_1_r37_acc0 = or i64 0, %exit23_1_r37_wide0
  %exit23_1_r37_p1 = getelementptr i8, ptr %exit23_1_r37_ptr, i64 1
  %exit23_1_r37_raw1 = load i8, ptr %exit23_1_r37_p1, align 1
  %exit23_1_r37_wide1 = zext i8 %exit23_1_r37_raw1 to i64
  %exit23_1_r37_shift1 = shl i64 %exit23_1_r37_wide1, 8
  %exit23_1_r37_acc1 = or i64 %exit23_1_r37_acc0, %exit23_1_r37_shift1
  %exit23_1_r37_p2 = getelementptr i8, ptr %exit23_1_r37_ptr, i64 2
  %exit23_1_r37_raw2 = load i8, ptr %exit23_1_r37_p2, align 1
  %exit23_1_r37_wide2 = zext i8 %exit23_1_r37_raw2 to i64
  %exit23_1_r37_shift2 = shl i64 %exit23_1_r37_wide2, 16
  %exit23_1_r37_acc2 = or i64 %exit23_1_r37_acc1, %exit23_1_r37_shift2
  %exit23_1_r37_p3 = getelementptr i8, ptr %exit23_1_r37_ptr, i64 3
  %exit23_1_r37_raw3 = load i8, ptr %exit23_1_r37_p3, align 1
  %exit23_1_r37_wide3 = zext i8 %exit23_1_r37_raw3 to i64
  %exit23_1_r37_shift3 = shl i64 %exit23_1_r37_wide3, 24
  %exit23_1_r37_acc3 = or i64 %exit23_1_r37_acc2, %exit23_1_r37_shift3
  %exit23_1_r37_p4 = getelementptr i8, ptr %exit23_1_r37_ptr, i64 4
  %exit23_1_r37_raw4 = load i8, ptr %exit23_1_r37_p4, align 1
  %exit23_1_r37_wide4 = zext i8 %exit23_1_r37_raw4 to i64
  %exit23_1_r37_shift4 = shl i64 %exit23_1_r37_wide4, 32
  %exit23_1_r37_acc4 = or i64 %exit23_1_r37_acc3, %exit23_1_r37_shift4
  %exit23_1_r37_p5 = getelementptr i8, ptr %exit23_1_r37_ptr, i64 5
  %exit23_1_r37_raw5 = load i8, ptr %exit23_1_r37_p5, align 1
  %exit23_1_r37_wide5 = zext i8 %exit23_1_r37_raw5 to i64
  %exit23_1_r37_shift5 = shl i64 %exit23_1_r37_wide5, 40
  %exit23_1_r37_acc5 = or i64 %exit23_1_r37_acc4, %exit23_1_r37_shift5
  %exit23_1_r37_p6 = getelementptr i8, ptr %exit23_1_r37_ptr, i64 6
  %exit23_1_r37_raw6 = load i8, ptr %exit23_1_r37_p6, align 1
  %exit23_1_r37_wide6 = zext i8 %exit23_1_r37_raw6 to i64
  %exit23_1_r37_shift6 = shl i64 %exit23_1_r37_wide6, 48
  %exit23_1_r37_acc6 = or i64 %exit23_1_r37_acc5, %exit23_1_r37_shift6
  %exit23_1_r37_p7 = getelementptr i8, ptr %exit23_1_r37_ptr, i64 7
  %exit23_1_r37_raw7 = load i8, ptr %exit23_1_r37_p7, align 1
  %exit23_1_r37_wide7 = zext i8 %exit23_1_r37_raw7 to i64
  %exit23_1_r37_shift7 = shl i64 %exit23_1_r37_wide7, 56
  %exit23_1_r37 = or i64 %exit23_1_r37_acc6, %exit23_1_r37_shift7
  %exit23_out1_ptr = getelementptr i8, ptr %frame, i64 380
  %exit23_out1_byte0 = trunc i64 %exit23_1_r37 to i8
  %exit23_out1_p0 = getelementptr i8, ptr %exit23_out1_ptr, i64 0
  store i8 %exit23_out1_byte0, ptr %exit23_out1_p0, align 1
  %exit23_out1_shift1 = lshr i64 %exit23_1_r37, 8
  %exit23_out1_byte1 = trunc i64 %exit23_out1_shift1 to i8
  %exit23_out1_p1 = getelementptr i8, ptr %exit23_out1_ptr, i64 1
  store i8 %exit23_out1_byte1, ptr %exit23_out1_p1, align 1
  %exit23_out1_shift2 = lshr i64 %exit23_1_r37, 16
  %exit23_out1_byte2 = trunc i64 %exit23_out1_shift2 to i8
  %exit23_out1_p2 = getelementptr i8, ptr %exit23_out1_ptr, i64 2
  store i8 %exit23_out1_byte2, ptr %exit23_out1_p2, align 1
  %exit23_out1_shift3 = lshr i64 %exit23_1_r37, 24
  %exit23_out1_byte3 = trunc i64 %exit23_out1_shift3 to i8
  %exit23_out1_p3 = getelementptr i8, ptr %exit23_out1_ptr, i64 3
  store i8 %exit23_out1_byte3, ptr %exit23_out1_p3, align 1
  %exit23_out1_shift4 = lshr i64 %exit23_1_r37, 32
  %exit23_out1_byte4 = trunc i64 %exit23_out1_shift4 to i8
  %exit23_out1_p4 = getelementptr i8, ptr %exit23_out1_ptr, i64 4
  store i8 %exit23_out1_byte4, ptr %exit23_out1_p4, align 1
  %exit23_out1_shift5 = lshr i64 %exit23_1_r37, 40
  %exit23_out1_byte5 = trunc i64 %exit23_out1_shift5 to i8
  %exit23_out1_p5 = getelementptr i8, ptr %exit23_out1_ptr, i64 5
  store i8 %exit23_out1_byte5, ptr %exit23_out1_p5, align 1
  %exit23_out1_shift6 = lshr i64 %exit23_1_r37, 48
  %exit23_out1_byte6 = trunc i64 %exit23_out1_shift6 to i8
  %exit23_out1_p6 = getelementptr i8, ptr %exit23_out1_ptr, i64 6
  store i8 %exit23_out1_byte6, ptr %exit23_out1_p6, align 1
  %exit23_out1_shift7 = lshr i64 %exit23_1_r37, 56
  %exit23_out1_byte7 = trunc i64 %exit23_out1_shift7 to i8
  %exit23_out1_p7 = getelementptr i8, ptr %exit23_out1_ptr, i64 7
  store i8 %exit23_out1_byte7, ptr %exit23_out1_p7, align 1
  store i32 4294967295, ptr %pc_ptr, align 1
  store i32 2, ptr %status_ptr, align 1
  ret i32 0
step24:
  %fuel24 = load i32, ptr %fuel, align 1
  %hasfuel24 = icmp ne i32 %fuel24, 0
  br i1 %hasfuel24, label %execute24, label %yield
execute24:
  %remaining24 = sub i32 %fuel24, 1
  store i32 %remaining24, ptr %fuel, align 1
  store i32 25, ptr %pc_ptr, align 1
  br label %dispatch
step25:
  %fuel25 = load i32, ptr %fuel, align 1
  %hasfuel25 = icmp ne i32 %fuel25, 0
  br i1 %hasfuel25, label %execute25, label %yield
execute25:
  %remaining25 = sub i32 %fuel25, 1
  store i32 %remaining25, ptr %fuel, align 1
  store i32 4, ptr %pred_ptr, align 1
  store i32 48, ptr %pc_ptr, align 1
  br label %dispatch
step26:
  %fuel26 = load i32, ptr %fuel, align 1
  %hasfuel26 = icmp ne i32 %fuel26, 0
  br i1 %hasfuel26, label %execute26, label %yield
execute26:
  %remaining26 = sub i32 %fuel26, 1
  store i32 %remaining26, ptr %fuel, align 1
  store i32 27, ptr %pc_ptr, align 1
  br label %dispatch
step27:
  %fuel27 = load i32, ptr %fuel, align 1
  %hasfuel27 = icmp ne i32 %fuel27, 0
  br i1 %hasfuel27, label %execute27, label %yield
execute27:
  %remaining27 = sub i32 %fuel27, 1
  store i32 %remaining27, ptr %fuel, align 1
  %step27_r22 = add i64 0, 1
  %save27_r22_ptr = getelementptr i8, ptr %frame, i64 258
  %save27_r22_byte0 = trunc i64 %step27_r22 to i8
  %save27_r22_p0 = getelementptr i8, ptr %save27_r22_ptr, i64 0
  store i8 %save27_r22_byte0, ptr %save27_r22_p0, align 1
  %save27_r22_shift1 = lshr i64 %step27_r22, 8
  %save27_r22_byte1 = trunc i64 %save27_r22_shift1 to i8
  %save27_r22_p1 = getelementptr i8, ptr %save27_r22_ptr, i64 1
  store i8 %save27_r22_byte1, ptr %save27_r22_p1, align 1
  %save27_r22_shift2 = lshr i64 %step27_r22, 16
  %save27_r22_byte2 = trunc i64 %save27_r22_shift2 to i8
  %save27_r22_p2 = getelementptr i8, ptr %save27_r22_ptr, i64 2
  store i8 %save27_r22_byte2, ptr %save27_r22_p2, align 1
  %save27_r22_shift3 = lshr i64 %step27_r22, 24
  %save27_r22_byte3 = trunc i64 %save27_r22_shift3 to i8
  %save27_r22_p3 = getelementptr i8, ptr %save27_r22_ptr, i64 3
  store i8 %save27_r22_byte3, ptr %save27_r22_p3, align 1
  %save27_r22_shift4 = lshr i64 %step27_r22, 32
  %save27_r22_byte4 = trunc i64 %save27_r22_shift4 to i8
  %save27_r22_p4 = getelementptr i8, ptr %save27_r22_ptr, i64 4
  store i8 %save27_r22_byte4, ptr %save27_r22_p4, align 1
  %save27_r22_shift5 = lshr i64 %step27_r22, 40
  %save27_r22_byte5 = trunc i64 %save27_r22_shift5 to i8
  %save27_r22_p5 = getelementptr i8, ptr %save27_r22_ptr, i64 5
  store i8 %save27_r22_byte5, ptr %save27_r22_p5, align 1
  %save27_r22_shift6 = lshr i64 %step27_r22, 48
  %save27_r22_byte6 = trunc i64 %save27_r22_shift6 to i8
  %save27_r22_p6 = getelementptr i8, ptr %save27_r22_ptr, i64 6
  store i8 %save27_r22_byte6, ptr %save27_r22_p6, align 1
  %save27_r22_shift7 = lshr i64 %step27_r22, 56
  %save27_r22_byte7 = trunc i64 %save27_r22_shift7 to i8
  %save27_r22_p7 = getelementptr i8, ptr %save27_r22_ptr, i64 7
  store i8 %save27_r22_byte7, ptr %save27_r22_p7, align 1
  store i32 28, ptr %pc_ptr, align 1
  br label %dispatch
step28:
  %fuel28 = load i32, ptr %fuel, align 1
  %hasfuel28 = icmp ne i32 %fuel28, 0
  br i1 %hasfuel28, label %execute28, label %yield
execute28:
  %remaining28 = sub i32 %fuel28, 1
  store i32 %remaining28, ptr %fuel, align 1
  %step28_r19_ptr = getelementptr i8, ptr %frame, i64 241
  %step28_r19_p0 = getelementptr i8, ptr %step28_r19_ptr, i64 0
  %step28_r19_raw0 = load i8, ptr %step28_r19_p0, align 1
  %step28_r19_wide0 = zext i8 %step28_r19_raw0 to i64
  %step28_r19_acc0 = or i64 0, %step28_r19_wide0
  %step28_r19_p1 = getelementptr i8, ptr %step28_r19_ptr, i64 1
  %step28_r19_raw1 = load i8, ptr %step28_r19_p1, align 1
  %step28_r19_wide1 = zext i8 %step28_r19_raw1 to i64
  %step28_r19_shift1 = shl i64 %step28_r19_wide1, 8
  %step28_r19_acc1 = or i64 %step28_r19_acc0, %step28_r19_shift1
  %step28_r19_p2 = getelementptr i8, ptr %step28_r19_ptr, i64 2
  %step28_r19_raw2 = load i8, ptr %step28_r19_p2, align 1
  %step28_r19_wide2 = zext i8 %step28_r19_raw2 to i64
  %step28_r19_shift2 = shl i64 %step28_r19_wide2, 16
  %step28_r19_acc2 = or i64 %step28_r19_acc1, %step28_r19_shift2
  %step28_r19_p3 = getelementptr i8, ptr %step28_r19_ptr, i64 3
  %step28_r19_raw3 = load i8, ptr %step28_r19_p3, align 1
  %step28_r19_wide3 = zext i8 %step28_r19_raw3 to i64
  %step28_r19_shift3 = shl i64 %step28_r19_wide3, 24
  %step28_r19_acc3 = or i64 %step28_r19_acc2, %step28_r19_shift3
  %step28_r19_p4 = getelementptr i8, ptr %step28_r19_ptr, i64 4
  %step28_r19_raw4 = load i8, ptr %step28_r19_p4, align 1
  %step28_r19_wide4 = zext i8 %step28_r19_raw4 to i64
  %step28_r19_shift4 = shl i64 %step28_r19_wide4, 32
  %step28_r19_acc4 = or i64 %step28_r19_acc3, %step28_r19_shift4
  %step28_r19_p5 = getelementptr i8, ptr %step28_r19_ptr, i64 5
  %step28_r19_raw5 = load i8, ptr %step28_r19_p5, align 1
  %step28_r19_wide5 = zext i8 %step28_r19_raw5 to i64
  %step28_r19_shift5 = shl i64 %step28_r19_wide5, 40
  %step28_r19_acc5 = or i64 %step28_r19_acc4, %step28_r19_shift5
  %step28_r19_p6 = getelementptr i8, ptr %step28_r19_ptr, i64 6
  %step28_r19_raw6 = load i8, ptr %step28_r19_p6, align 1
  %step28_r19_wide6 = zext i8 %step28_r19_raw6 to i64
  %step28_r19_shift6 = shl i64 %step28_r19_wide6, 48
  %step28_r19_acc6 = or i64 %step28_r19_acc5, %step28_r19_shift6
  %step28_r19_p7 = getelementptr i8, ptr %step28_r19_ptr, i64 7
  %step28_r19_raw7 = load i8, ptr %step28_r19_p7, align 1
  %step28_r19_wide7 = zext i8 %step28_r19_raw7 to i64
  %step28_r19_shift7 = shl i64 %step28_r19_wide7, 56
  %step28_r19 = or i64 %step28_r19_acc6, %step28_r19_shift7
  %step28_r22_ptr = getelementptr i8, ptr %frame, i64 258
  %step28_r22_p0 = getelementptr i8, ptr %step28_r22_ptr, i64 0
  %step28_r22_raw0 = load i8, ptr %step28_r22_p0, align 1
  %step28_r22_wide0 = zext i8 %step28_r22_raw0 to i64
  %step28_r22_acc0 = or i64 0, %step28_r22_wide0
  %step28_r22_p1 = getelementptr i8, ptr %step28_r22_ptr, i64 1
  %step28_r22_raw1 = load i8, ptr %step28_r22_p1, align 1
  %step28_r22_wide1 = zext i8 %step28_r22_raw1 to i64
  %step28_r22_shift1 = shl i64 %step28_r22_wide1, 8
  %step28_r22_acc1 = or i64 %step28_r22_acc0, %step28_r22_shift1
  %step28_r22_p2 = getelementptr i8, ptr %step28_r22_ptr, i64 2
  %step28_r22_raw2 = load i8, ptr %step28_r22_p2, align 1
  %step28_r22_wide2 = zext i8 %step28_r22_raw2 to i64
  %step28_r22_shift2 = shl i64 %step28_r22_wide2, 16
  %step28_r22_acc2 = or i64 %step28_r22_acc1, %step28_r22_shift2
  %step28_r22_p3 = getelementptr i8, ptr %step28_r22_ptr, i64 3
  %step28_r22_raw3 = load i8, ptr %step28_r22_p3, align 1
  %step28_r22_wide3 = zext i8 %step28_r22_raw3 to i64
  %step28_r22_shift3 = shl i64 %step28_r22_wide3, 24
  %step28_r22_acc3 = or i64 %step28_r22_acc2, %step28_r22_shift3
  %step28_r22_p4 = getelementptr i8, ptr %step28_r22_ptr, i64 4
  %step28_r22_raw4 = load i8, ptr %step28_r22_p4, align 1
  %step28_r22_wide4 = zext i8 %step28_r22_raw4 to i64
  %step28_r22_shift4 = shl i64 %step28_r22_wide4, 32
  %step28_r22_acc4 = or i64 %step28_r22_acc3, %step28_r22_shift4
  %step28_r22_p5 = getelementptr i8, ptr %step28_r22_ptr, i64 5
  %step28_r22_raw5 = load i8, ptr %step28_r22_p5, align 1
  %step28_r22_wide5 = zext i8 %step28_r22_raw5 to i64
  %step28_r22_shift5 = shl i64 %step28_r22_wide5, 40
  %step28_r22_acc5 = or i64 %step28_r22_acc4, %step28_r22_shift5
  %step28_r22_p6 = getelementptr i8, ptr %step28_r22_ptr, i64 6
  %step28_r22_raw6 = load i8, ptr %step28_r22_p6, align 1
  %step28_r22_wide6 = zext i8 %step28_r22_raw6 to i64
  %step28_r22_shift6 = shl i64 %step28_r22_wide6, 48
  %step28_r22_acc6 = or i64 %step28_r22_acc5, %step28_r22_shift6
  %step28_r22_p7 = getelementptr i8, ptr %step28_r22_ptr, i64 7
  %step28_r22_raw7 = load i8, ptr %step28_r22_p7, align 1
  %step28_r22_wide7 = zext i8 %step28_r22_raw7 to i64
  %step28_r22_shift7 = shl i64 %step28_r22_wide7, 56
  %step28_r22 = or i64 %step28_r22_acc6, %step28_r22_shift7
  %step28_r23 = icmp eq i64 %step28_r19, %step28_r22
  %save28_r23_ptr = getelementptr i8, ptr %frame, i64 266
  %save28_r23_byte = zext i1 %step28_r23 to i8
  store i8 %save28_r23_byte, ptr %save28_r23_ptr, align 1
  store i32 29, ptr %pc_ptr, align 1
  br label %dispatch
step29:
  %fuel29 = load i32, ptr %fuel, align 1
  %hasfuel29 = icmp ne i32 %fuel29, 0
  br i1 %hasfuel29, label %execute29, label %yield
execute29:
  %remaining29 = sub i32 %fuel29, 1
  store i32 %remaining29, ptr %fuel, align 1
  %branch29_ptr = getelementptr i8, ptr %frame, i64 266
  %branch29_byte = load i8, ptr %branch29_ptr, align 1
  %branch29_valid = icmp ule i8 %branch29_byte, 1
  br i1 %branch29_valid, label %branch29_step29_good, label %actor_failure
branch29_step29_good:
  %branch29 = icmp eq i8 %branch29_byte, 1
  store i32 5, ptr %pred_ptr, align 1
  %nextpc29 = select i1 %branch29, i32 30, i32 34
  store i32 %nextpc29, ptr %pc_ptr, align 1
  br label %dispatch
step30:
  %fuel30 = load i32, ptr %fuel, align 1
  %hasfuel30 = icmp ne i32 %fuel30, 0
  br i1 %hasfuel30, label %execute30, label %yield
execute30:
  %remaining30 = sub i32 %fuel30, 1
  store i32 %remaining30, ptr %fuel, align 1
  store i32 31, ptr %pc_ptr, align 1
  br label %dispatch
step31:
  %fuel31 = load i32, ptr %fuel, align 1
  %hasfuel31 = icmp ne i32 %fuel31, 0
  br i1 %hasfuel31, label %execute31, label %yield
execute31:
  %remaining31 = sub i32 %fuel31, 1
  store i32 %remaining31, ptr %fuel, align 1
  %step31_r24 = add i64 0, 1
  %save31_r24_ptr = getelementptr i8, ptr %frame, i64 267
  %save31_r24_byte0 = trunc i64 %step31_r24 to i8
  %save31_r24_p0 = getelementptr i8, ptr %save31_r24_ptr, i64 0
  store i8 %save31_r24_byte0, ptr %save31_r24_p0, align 1
  %save31_r24_shift1 = lshr i64 %step31_r24, 8
  %save31_r24_byte1 = trunc i64 %save31_r24_shift1 to i8
  %save31_r24_p1 = getelementptr i8, ptr %save31_r24_ptr, i64 1
  store i8 %save31_r24_byte1, ptr %save31_r24_p1, align 1
  %save31_r24_shift2 = lshr i64 %step31_r24, 16
  %save31_r24_byte2 = trunc i64 %save31_r24_shift2 to i8
  %save31_r24_p2 = getelementptr i8, ptr %save31_r24_ptr, i64 2
  store i8 %save31_r24_byte2, ptr %save31_r24_p2, align 1
  %save31_r24_shift3 = lshr i64 %step31_r24, 24
  %save31_r24_byte3 = trunc i64 %save31_r24_shift3 to i8
  %save31_r24_p3 = getelementptr i8, ptr %save31_r24_ptr, i64 3
  store i8 %save31_r24_byte3, ptr %save31_r24_p3, align 1
  %save31_r24_shift4 = lshr i64 %step31_r24, 32
  %save31_r24_byte4 = trunc i64 %save31_r24_shift4 to i8
  %save31_r24_p4 = getelementptr i8, ptr %save31_r24_ptr, i64 4
  store i8 %save31_r24_byte4, ptr %save31_r24_p4, align 1
  %save31_r24_shift5 = lshr i64 %step31_r24, 40
  %save31_r24_byte5 = trunc i64 %save31_r24_shift5 to i8
  %save31_r24_p5 = getelementptr i8, ptr %save31_r24_ptr, i64 5
  store i8 %save31_r24_byte5, ptr %save31_r24_p5, align 1
  %save31_r24_shift6 = lshr i64 %step31_r24, 48
  %save31_r24_byte6 = trunc i64 %save31_r24_shift6 to i8
  %save31_r24_p6 = getelementptr i8, ptr %save31_r24_ptr, i64 6
  store i8 %save31_r24_byte6, ptr %save31_r24_p6, align 1
  %save31_r24_shift7 = lshr i64 %step31_r24, 56
  %save31_r24_byte7 = trunc i64 %save31_r24_shift7 to i8
  %save31_r24_p7 = getelementptr i8, ptr %save31_r24_ptr, i64 7
  store i8 %save31_r24_byte7, ptr %save31_r24_p7, align 1
  store i32 32, ptr %pc_ptr, align 1
  br label %dispatch
step32:
  %fuel32 = load i32, ptr %fuel, align 1
  %hasfuel32 = icmp ne i32 %fuel32, 0
  br i1 %hasfuel32, label %execute32, label %yield
execute32:
  %remaining32 = sub i32 %fuel32, 1
  store i32 %remaining32, ptr %fuel, align 1
  %step32_r17_ptr = getelementptr i8, ptr %frame, i64 225
  %step32_r17_p0 = getelementptr i8, ptr %step32_r17_ptr, i64 0
  %step32_r17_raw0 = load i8, ptr %step32_r17_p0, align 1
  %step32_r17_wide0 = zext i8 %step32_r17_raw0 to i64
  %step32_r17_acc0 = or i64 0, %step32_r17_wide0
  %step32_r17_p1 = getelementptr i8, ptr %step32_r17_ptr, i64 1
  %step32_r17_raw1 = load i8, ptr %step32_r17_p1, align 1
  %step32_r17_wide1 = zext i8 %step32_r17_raw1 to i64
  %step32_r17_shift1 = shl i64 %step32_r17_wide1, 8
  %step32_r17_acc1 = or i64 %step32_r17_acc0, %step32_r17_shift1
  %step32_r17_p2 = getelementptr i8, ptr %step32_r17_ptr, i64 2
  %step32_r17_raw2 = load i8, ptr %step32_r17_p2, align 1
  %step32_r17_wide2 = zext i8 %step32_r17_raw2 to i64
  %step32_r17_shift2 = shl i64 %step32_r17_wide2, 16
  %step32_r17_acc2 = or i64 %step32_r17_acc1, %step32_r17_shift2
  %step32_r17_p3 = getelementptr i8, ptr %step32_r17_ptr, i64 3
  %step32_r17_raw3 = load i8, ptr %step32_r17_p3, align 1
  %step32_r17_wide3 = zext i8 %step32_r17_raw3 to i64
  %step32_r17_shift3 = shl i64 %step32_r17_wide3, 24
  %step32_r17_acc3 = or i64 %step32_r17_acc2, %step32_r17_shift3
  %step32_r17_p4 = getelementptr i8, ptr %step32_r17_ptr, i64 4
  %step32_r17_raw4 = load i8, ptr %step32_r17_p4, align 1
  %step32_r17_wide4 = zext i8 %step32_r17_raw4 to i64
  %step32_r17_shift4 = shl i64 %step32_r17_wide4, 32
  %step32_r17_acc4 = or i64 %step32_r17_acc3, %step32_r17_shift4
  %step32_r17_p5 = getelementptr i8, ptr %step32_r17_ptr, i64 5
  %step32_r17_raw5 = load i8, ptr %step32_r17_p5, align 1
  %step32_r17_wide5 = zext i8 %step32_r17_raw5 to i64
  %step32_r17_shift5 = shl i64 %step32_r17_wide5, 40
  %step32_r17_acc5 = or i64 %step32_r17_acc4, %step32_r17_shift5
  %step32_r17_p6 = getelementptr i8, ptr %step32_r17_ptr, i64 6
  %step32_r17_raw6 = load i8, ptr %step32_r17_p6, align 1
  %step32_r17_wide6 = zext i8 %step32_r17_raw6 to i64
  %step32_r17_shift6 = shl i64 %step32_r17_wide6, 48
  %step32_r17_acc6 = or i64 %step32_r17_acc5, %step32_r17_shift6
  %step32_r17_p7 = getelementptr i8, ptr %step32_r17_ptr, i64 7
  %step32_r17_raw7 = load i8, ptr %step32_r17_p7, align 1
  %step32_r17_wide7 = zext i8 %step32_r17_raw7 to i64
  %step32_r17_shift7 = shl i64 %step32_r17_wide7, 56
  %step32_r17 = or i64 %step32_r17_acc6, %step32_r17_shift7
  %step32_r24_ptr = getelementptr i8, ptr %frame, i64 267
  %step32_r24_p0 = getelementptr i8, ptr %step32_r24_ptr, i64 0
  %step32_r24_raw0 = load i8, ptr %step32_r24_p0, align 1
  %step32_r24_wide0 = zext i8 %step32_r24_raw0 to i64
  %step32_r24_acc0 = or i64 0, %step32_r24_wide0
  %step32_r24_p1 = getelementptr i8, ptr %step32_r24_ptr, i64 1
  %step32_r24_raw1 = load i8, ptr %step32_r24_p1, align 1
  %step32_r24_wide1 = zext i8 %step32_r24_raw1 to i64
  %step32_r24_shift1 = shl i64 %step32_r24_wide1, 8
  %step32_r24_acc1 = or i64 %step32_r24_acc0, %step32_r24_shift1
  %step32_r24_p2 = getelementptr i8, ptr %step32_r24_ptr, i64 2
  %step32_r24_raw2 = load i8, ptr %step32_r24_p2, align 1
  %step32_r24_wide2 = zext i8 %step32_r24_raw2 to i64
  %step32_r24_shift2 = shl i64 %step32_r24_wide2, 16
  %step32_r24_acc2 = or i64 %step32_r24_acc1, %step32_r24_shift2
  %step32_r24_p3 = getelementptr i8, ptr %step32_r24_ptr, i64 3
  %step32_r24_raw3 = load i8, ptr %step32_r24_p3, align 1
  %step32_r24_wide3 = zext i8 %step32_r24_raw3 to i64
  %step32_r24_shift3 = shl i64 %step32_r24_wide3, 24
  %step32_r24_acc3 = or i64 %step32_r24_acc2, %step32_r24_shift3
  %step32_r24_p4 = getelementptr i8, ptr %step32_r24_ptr, i64 4
  %step32_r24_raw4 = load i8, ptr %step32_r24_p4, align 1
  %step32_r24_wide4 = zext i8 %step32_r24_raw4 to i64
  %step32_r24_shift4 = shl i64 %step32_r24_wide4, 32
  %step32_r24_acc4 = or i64 %step32_r24_acc3, %step32_r24_shift4
  %step32_r24_p5 = getelementptr i8, ptr %step32_r24_ptr, i64 5
  %step32_r24_raw5 = load i8, ptr %step32_r24_p5, align 1
  %step32_r24_wide5 = zext i8 %step32_r24_raw5 to i64
  %step32_r24_shift5 = shl i64 %step32_r24_wide5, 40
  %step32_r24_acc5 = or i64 %step32_r24_acc4, %step32_r24_shift5
  %step32_r24_p6 = getelementptr i8, ptr %step32_r24_ptr, i64 6
  %step32_r24_raw6 = load i8, ptr %step32_r24_p6, align 1
  %step32_r24_wide6 = zext i8 %step32_r24_raw6 to i64
  %step32_r24_shift6 = shl i64 %step32_r24_wide6, 48
  %step32_r24_acc6 = or i64 %step32_r24_acc5, %step32_r24_shift6
  %step32_r24_p7 = getelementptr i8, ptr %step32_r24_ptr, i64 7
  %step32_r24_raw7 = load i8, ptr %step32_r24_p7, align 1
  %step32_r24_wide7 = zext i8 %step32_r24_raw7 to i64
  %step32_r24_shift7 = shl i64 %step32_r24_wide7, 56
  %step32_r24 = or i64 %step32_r24_acc6, %step32_r24_shift7
  %ntmp16 = call { i64, i1 } @llvm.uadd.with.overflow.i64(i64 %step32_r17, i64 %step32_r24)
  %step32_r25 = extractvalue { i64, i1 } %ntmp16, 0
  %ntmp17 = extractvalue { i64, i1 } %ntmp16, 1
  %ntmp18 = xor i1 %ntmp17, true
  br i1 %ntmp18, label %nestedok19, label %actor_failure
nestedok19:
  %save32_r25_ptr = getelementptr i8, ptr %frame, i64 275
  %save32_r25_byte0 = trunc i64 %step32_r25 to i8
  %save32_r25_p0 = getelementptr i8, ptr %save32_r25_ptr, i64 0
  store i8 %save32_r25_byte0, ptr %save32_r25_p0, align 1
  %save32_r25_shift1 = lshr i64 %step32_r25, 8
  %save32_r25_byte1 = trunc i64 %save32_r25_shift1 to i8
  %save32_r25_p1 = getelementptr i8, ptr %save32_r25_ptr, i64 1
  store i8 %save32_r25_byte1, ptr %save32_r25_p1, align 1
  %save32_r25_shift2 = lshr i64 %step32_r25, 16
  %save32_r25_byte2 = trunc i64 %save32_r25_shift2 to i8
  %save32_r25_p2 = getelementptr i8, ptr %save32_r25_ptr, i64 2
  store i8 %save32_r25_byte2, ptr %save32_r25_p2, align 1
  %save32_r25_shift3 = lshr i64 %step32_r25, 24
  %save32_r25_byte3 = trunc i64 %save32_r25_shift3 to i8
  %save32_r25_p3 = getelementptr i8, ptr %save32_r25_ptr, i64 3
  store i8 %save32_r25_byte3, ptr %save32_r25_p3, align 1
  %save32_r25_shift4 = lshr i64 %step32_r25, 32
  %save32_r25_byte4 = trunc i64 %save32_r25_shift4 to i8
  %save32_r25_p4 = getelementptr i8, ptr %save32_r25_ptr, i64 4
  store i8 %save32_r25_byte4, ptr %save32_r25_p4, align 1
  %save32_r25_shift5 = lshr i64 %step32_r25, 40
  %save32_r25_byte5 = trunc i64 %save32_r25_shift5 to i8
  %save32_r25_p5 = getelementptr i8, ptr %save32_r25_ptr, i64 5
  store i8 %save32_r25_byte5, ptr %save32_r25_p5, align 1
  %save32_r25_shift6 = lshr i64 %step32_r25, 48
  %save32_r25_byte6 = trunc i64 %save32_r25_shift6 to i8
  %save32_r25_p6 = getelementptr i8, ptr %save32_r25_ptr, i64 6
  store i8 %save32_r25_byte6, ptr %save32_r25_p6, align 1
  %save32_r25_shift7 = lshr i64 %step32_r25, 56
  %save32_r25_byte7 = trunc i64 %save32_r25_shift7 to i8
  %save32_r25_p7 = getelementptr i8, ptr %save32_r25_ptr, i64 7
  store i8 %save32_r25_byte7, ptr %save32_r25_p7, align 1
  store i32 33, ptr %pc_ptr, align 1
  br label %dispatch
step33:
  %fuel33 = load i32, ptr %fuel, align 1
  %hasfuel33 = icmp ne i32 %fuel33, 0
  br i1 %hasfuel33, label %execute33, label %yield
execute33:
  %remaining33 = sub i32 %fuel33, 1
  store i32 %remaining33, ptr %fuel, align 1
  store i32 6, ptr %pred_ptr, align 1
  store i32 48, ptr %pc_ptr, align 1
  br label %dispatch
step34:
  %fuel34 = load i32, ptr %fuel, align 1
  %hasfuel34 = icmp ne i32 %fuel34, 0
  br i1 %hasfuel34, label %execute34, label %yield
execute34:
  %remaining34 = sub i32 %fuel34, 1
  store i32 %remaining34, ptr %fuel, align 1
  store i32 35, ptr %pc_ptr, align 1
  br label %dispatch
step35:
  %fuel35 = load i32, ptr %fuel, align 1
  %hasfuel35 = icmp ne i32 %fuel35, 0
  br i1 %hasfuel35, label %execute35, label %yield
execute35:
  %remaining35 = sub i32 %fuel35, 1
  store i32 %remaining35, ptr %fuel, align 1
  %step35_r26 = add i64 0, 2
  %save35_r26_ptr = getelementptr i8, ptr %frame, i64 283
  %save35_r26_byte0 = trunc i64 %step35_r26 to i8
  %save35_r26_p0 = getelementptr i8, ptr %save35_r26_ptr, i64 0
  store i8 %save35_r26_byte0, ptr %save35_r26_p0, align 1
  %save35_r26_shift1 = lshr i64 %step35_r26, 8
  %save35_r26_byte1 = trunc i64 %save35_r26_shift1 to i8
  %save35_r26_p1 = getelementptr i8, ptr %save35_r26_ptr, i64 1
  store i8 %save35_r26_byte1, ptr %save35_r26_p1, align 1
  %save35_r26_shift2 = lshr i64 %step35_r26, 16
  %save35_r26_byte2 = trunc i64 %save35_r26_shift2 to i8
  %save35_r26_p2 = getelementptr i8, ptr %save35_r26_ptr, i64 2
  store i8 %save35_r26_byte2, ptr %save35_r26_p2, align 1
  %save35_r26_shift3 = lshr i64 %step35_r26, 24
  %save35_r26_byte3 = trunc i64 %save35_r26_shift3 to i8
  %save35_r26_p3 = getelementptr i8, ptr %save35_r26_ptr, i64 3
  store i8 %save35_r26_byte3, ptr %save35_r26_p3, align 1
  %save35_r26_shift4 = lshr i64 %step35_r26, 32
  %save35_r26_byte4 = trunc i64 %save35_r26_shift4 to i8
  %save35_r26_p4 = getelementptr i8, ptr %save35_r26_ptr, i64 4
  store i8 %save35_r26_byte4, ptr %save35_r26_p4, align 1
  %save35_r26_shift5 = lshr i64 %step35_r26, 40
  %save35_r26_byte5 = trunc i64 %save35_r26_shift5 to i8
  %save35_r26_p5 = getelementptr i8, ptr %save35_r26_ptr, i64 5
  store i8 %save35_r26_byte5, ptr %save35_r26_p5, align 1
  %save35_r26_shift6 = lshr i64 %step35_r26, 48
  %save35_r26_byte6 = trunc i64 %save35_r26_shift6 to i8
  %save35_r26_p6 = getelementptr i8, ptr %save35_r26_ptr, i64 6
  store i8 %save35_r26_byte6, ptr %save35_r26_p6, align 1
  %save35_r26_shift7 = lshr i64 %step35_r26, 56
  %save35_r26_byte7 = trunc i64 %save35_r26_shift7 to i8
  %save35_r26_p7 = getelementptr i8, ptr %save35_r26_ptr, i64 7
  store i8 %save35_r26_byte7, ptr %save35_r26_p7, align 1
  store i32 36, ptr %pc_ptr, align 1
  br label %dispatch
step36:
  %fuel36 = load i32, ptr %fuel, align 1
  %hasfuel36 = icmp ne i32 %fuel36, 0
  br i1 %hasfuel36, label %execute36, label %yield
execute36:
  %remaining36 = sub i32 %fuel36, 1
  store i32 %remaining36, ptr %fuel, align 1
  %step36_r19_ptr = getelementptr i8, ptr %frame, i64 241
  %step36_r19_p0 = getelementptr i8, ptr %step36_r19_ptr, i64 0
  %step36_r19_raw0 = load i8, ptr %step36_r19_p0, align 1
  %step36_r19_wide0 = zext i8 %step36_r19_raw0 to i64
  %step36_r19_acc0 = or i64 0, %step36_r19_wide0
  %step36_r19_p1 = getelementptr i8, ptr %step36_r19_ptr, i64 1
  %step36_r19_raw1 = load i8, ptr %step36_r19_p1, align 1
  %step36_r19_wide1 = zext i8 %step36_r19_raw1 to i64
  %step36_r19_shift1 = shl i64 %step36_r19_wide1, 8
  %step36_r19_acc1 = or i64 %step36_r19_acc0, %step36_r19_shift1
  %step36_r19_p2 = getelementptr i8, ptr %step36_r19_ptr, i64 2
  %step36_r19_raw2 = load i8, ptr %step36_r19_p2, align 1
  %step36_r19_wide2 = zext i8 %step36_r19_raw2 to i64
  %step36_r19_shift2 = shl i64 %step36_r19_wide2, 16
  %step36_r19_acc2 = or i64 %step36_r19_acc1, %step36_r19_shift2
  %step36_r19_p3 = getelementptr i8, ptr %step36_r19_ptr, i64 3
  %step36_r19_raw3 = load i8, ptr %step36_r19_p3, align 1
  %step36_r19_wide3 = zext i8 %step36_r19_raw3 to i64
  %step36_r19_shift3 = shl i64 %step36_r19_wide3, 24
  %step36_r19_acc3 = or i64 %step36_r19_acc2, %step36_r19_shift3
  %step36_r19_p4 = getelementptr i8, ptr %step36_r19_ptr, i64 4
  %step36_r19_raw4 = load i8, ptr %step36_r19_p4, align 1
  %step36_r19_wide4 = zext i8 %step36_r19_raw4 to i64
  %step36_r19_shift4 = shl i64 %step36_r19_wide4, 32
  %step36_r19_acc4 = or i64 %step36_r19_acc3, %step36_r19_shift4
  %step36_r19_p5 = getelementptr i8, ptr %step36_r19_ptr, i64 5
  %step36_r19_raw5 = load i8, ptr %step36_r19_p5, align 1
  %step36_r19_wide5 = zext i8 %step36_r19_raw5 to i64
  %step36_r19_shift5 = shl i64 %step36_r19_wide5, 40
  %step36_r19_acc5 = or i64 %step36_r19_acc4, %step36_r19_shift5
  %step36_r19_p6 = getelementptr i8, ptr %step36_r19_ptr, i64 6
  %step36_r19_raw6 = load i8, ptr %step36_r19_p6, align 1
  %step36_r19_wide6 = zext i8 %step36_r19_raw6 to i64
  %step36_r19_shift6 = shl i64 %step36_r19_wide6, 48
  %step36_r19_acc6 = or i64 %step36_r19_acc5, %step36_r19_shift6
  %step36_r19_p7 = getelementptr i8, ptr %step36_r19_ptr, i64 7
  %step36_r19_raw7 = load i8, ptr %step36_r19_p7, align 1
  %step36_r19_wide7 = zext i8 %step36_r19_raw7 to i64
  %step36_r19_shift7 = shl i64 %step36_r19_wide7, 56
  %step36_r19 = or i64 %step36_r19_acc6, %step36_r19_shift7
  %step36_r26_ptr = getelementptr i8, ptr %frame, i64 283
  %step36_r26_p0 = getelementptr i8, ptr %step36_r26_ptr, i64 0
  %step36_r26_raw0 = load i8, ptr %step36_r26_p0, align 1
  %step36_r26_wide0 = zext i8 %step36_r26_raw0 to i64
  %step36_r26_acc0 = or i64 0, %step36_r26_wide0
  %step36_r26_p1 = getelementptr i8, ptr %step36_r26_ptr, i64 1
  %step36_r26_raw1 = load i8, ptr %step36_r26_p1, align 1
  %step36_r26_wide1 = zext i8 %step36_r26_raw1 to i64
  %step36_r26_shift1 = shl i64 %step36_r26_wide1, 8
  %step36_r26_acc1 = or i64 %step36_r26_acc0, %step36_r26_shift1
  %step36_r26_p2 = getelementptr i8, ptr %step36_r26_ptr, i64 2
  %step36_r26_raw2 = load i8, ptr %step36_r26_p2, align 1
  %step36_r26_wide2 = zext i8 %step36_r26_raw2 to i64
  %step36_r26_shift2 = shl i64 %step36_r26_wide2, 16
  %step36_r26_acc2 = or i64 %step36_r26_acc1, %step36_r26_shift2
  %step36_r26_p3 = getelementptr i8, ptr %step36_r26_ptr, i64 3
  %step36_r26_raw3 = load i8, ptr %step36_r26_p3, align 1
  %step36_r26_wide3 = zext i8 %step36_r26_raw3 to i64
  %step36_r26_shift3 = shl i64 %step36_r26_wide3, 24
  %step36_r26_acc3 = or i64 %step36_r26_acc2, %step36_r26_shift3
  %step36_r26_p4 = getelementptr i8, ptr %step36_r26_ptr, i64 4
  %step36_r26_raw4 = load i8, ptr %step36_r26_p4, align 1
  %step36_r26_wide4 = zext i8 %step36_r26_raw4 to i64
  %step36_r26_shift4 = shl i64 %step36_r26_wide4, 32
  %step36_r26_acc4 = or i64 %step36_r26_acc3, %step36_r26_shift4
  %step36_r26_p5 = getelementptr i8, ptr %step36_r26_ptr, i64 5
  %step36_r26_raw5 = load i8, ptr %step36_r26_p5, align 1
  %step36_r26_wide5 = zext i8 %step36_r26_raw5 to i64
  %step36_r26_shift5 = shl i64 %step36_r26_wide5, 40
  %step36_r26_acc5 = or i64 %step36_r26_acc4, %step36_r26_shift5
  %step36_r26_p6 = getelementptr i8, ptr %step36_r26_ptr, i64 6
  %step36_r26_raw6 = load i8, ptr %step36_r26_p6, align 1
  %step36_r26_wide6 = zext i8 %step36_r26_raw6 to i64
  %step36_r26_shift6 = shl i64 %step36_r26_wide6, 48
  %step36_r26_acc6 = or i64 %step36_r26_acc5, %step36_r26_shift6
  %step36_r26_p7 = getelementptr i8, ptr %step36_r26_ptr, i64 7
  %step36_r26_raw7 = load i8, ptr %step36_r26_p7, align 1
  %step36_r26_wide7 = zext i8 %step36_r26_raw7 to i64
  %step36_r26_shift7 = shl i64 %step36_r26_wide7, 56
  %step36_r26 = or i64 %step36_r26_acc6, %step36_r26_shift7
  %step36_r27 = icmp eq i64 %step36_r19, %step36_r26
  %save36_r27_ptr = getelementptr i8, ptr %frame, i64 291
  %save36_r27_byte = zext i1 %step36_r27 to i8
  store i8 %save36_r27_byte, ptr %save36_r27_ptr, align 1
  store i32 37, ptr %pc_ptr, align 1
  br label %dispatch
step37:
  %fuel37 = load i32, ptr %fuel, align 1
  %hasfuel37 = icmp ne i32 %fuel37, 0
  br i1 %hasfuel37, label %execute37, label %yield
execute37:
  %remaining37 = sub i32 %fuel37, 1
  store i32 %remaining37, ptr %fuel, align 1
  %branch37_ptr = getelementptr i8, ptr %frame, i64 291
  %branch37_byte = load i8, ptr %branch37_ptr, align 1
  %branch37_valid = icmp ule i8 %branch37_byte, 1
  br i1 %branch37_valid, label %branch37_step37_good, label %actor_failure
branch37_step37_good:
  %branch37 = icmp eq i8 %branch37_byte, 1
  store i32 7, ptr %pred_ptr, align 1
  %nextpc37 = select i1 %branch37, i32 38, i32 42
  store i32 %nextpc37, ptr %pc_ptr, align 1
  br label %dispatch
step38:
  %fuel38 = load i32, ptr %fuel, align 1
  %hasfuel38 = icmp ne i32 %fuel38, 0
  br i1 %hasfuel38, label %execute38, label %yield
execute38:
  %remaining38 = sub i32 %fuel38, 1
  store i32 %remaining38, ptr %fuel, align 1
  store i32 39, ptr %pc_ptr, align 1
  br label %dispatch
step39:
  %fuel39 = load i32, ptr %fuel, align 1
  %hasfuel39 = icmp ne i32 %fuel39, 0
  br i1 %hasfuel39, label %execute39, label %yield
execute39:
  %remaining39 = sub i32 %fuel39, 1
  store i32 %remaining39, ptr %fuel, align 1
  %step39_r28 = add i64 0, 3
  %save39_r28_ptr = getelementptr i8, ptr %frame, i64 292
  %save39_r28_byte0 = trunc i64 %step39_r28 to i8
  %save39_r28_p0 = getelementptr i8, ptr %save39_r28_ptr, i64 0
  store i8 %save39_r28_byte0, ptr %save39_r28_p0, align 1
  %save39_r28_shift1 = lshr i64 %step39_r28, 8
  %save39_r28_byte1 = trunc i64 %save39_r28_shift1 to i8
  %save39_r28_p1 = getelementptr i8, ptr %save39_r28_ptr, i64 1
  store i8 %save39_r28_byte1, ptr %save39_r28_p1, align 1
  %save39_r28_shift2 = lshr i64 %step39_r28, 16
  %save39_r28_byte2 = trunc i64 %save39_r28_shift2 to i8
  %save39_r28_p2 = getelementptr i8, ptr %save39_r28_ptr, i64 2
  store i8 %save39_r28_byte2, ptr %save39_r28_p2, align 1
  %save39_r28_shift3 = lshr i64 %step39_r28, 24
  %save39_r28_byte3 = trunc i64 %save39_r28_shift3 to i8
  %save39_r28_p3 = getelementptr i8, ptr %save39_r28_ptr, i64 3
  store i8 %save39_r28_byte3, ptr %save39_r28_p3, align 1
  %save39_r28_shift4 = lshr i64 %step39_r28, 32
  %save39_r28_byte4 = trunc i64 %save39_r28_shift4 to i8
  %save39_r28_p4 = getelementptr i8, ptr %save39_r28_ptr, i64 4
  store i8 %save39_r28_byte4, ptr %save39_r28_p4, align 1
  %save39_r28_shift5 = lshr i64 %step39_r28, 40
  %save39_r28_byte5 = trunc i64 %save39_r28_shift5 to i8
  %save39_r28_p5 = getelementptr i8, ptr %save39_r28_ptr, i64 5
  store i8 %save39_r28_byte5, ptr %save39_r28_p5, align 1
  %save39_r28_shift6 = lshr i64 %step39_r28, 48
  %save39_r28_byte6 = trunc i64 %save39_r28_shift6 to i8
  %save39_r28_p6 = getelementptr i8, ptr %save39_r28_ptr, i64 6
  store i8 %save39_r28_byte6, ptr %save39_r28_p6, align 1
  %save39_r28_shift7 = lshr i64 %step39_r28, 56
  %save39_r28_byte7 = trunc i64 %save39_r28_shift7 to i8
  %save39_r28_p7 = getelementptr i8, ptr %save39_r28_ptr, i64 7
  store i8 %save39_r28_byte7, ptr %save39_r28_p7, align 1
  store i32 40, ptr %pc_ptr, align 1
  br label %dispatch
step40:
  %fuel40 = load i32, ptr %fuel, align 1
  %hasfuel40 = icmp ne i32 %fuel40, 0
  br i1 %hasfuel40, label %execute40, label %yield
execute40:
  %remaining40 = sub i32 %fuel40, 1
  store i32 %remaining40, ptr %fuel, align 1
  %step40_r17_ptr = getelementptr i8, ptr %frame, i64 225
  %step40_r17_p0 = getelementptr i8, ptr %step40_r17_ptr, i64 0
  %step40_r17_raw0 = load i8, ptr %step40_r17_p0, align 1
  %step40_r17_wide0 = zext i8 %step40_r17_raw0 to i64
  %step40_r17_acc0 = or i64 0, %step40_r17_wide0
  %step40_r17_p1 = getelementptr i8, ptr %step40_r17_ptr, i64 1
  %step40_r17_raw1 = load i8, ptr %step40_r17_p1, align 1
  %step40_r17_wide1 = zext i8 %step40_r17_raw1 to i64
  %step40_r17_shift1 = shl i64 %step40_r17_wide1, 8
  %step40_r17_acc1 = or i64 %step40_r17_acc0, %step40_r17_shift1
  %step40_r17_p2 = getelementptr i8, ptr %step40_r17_ptr, i64 2
  %step40_r17_raw2 = load i8, ptr %step40_r17_p2, align 1
  %step40_r17_wide2 = zext i8 %step40_r17_raw2 to i64
  %step40_r17_shift2 = shl i64 %step40_r17_wide2, 16
  %step40_r17_acc2 = or i64 %step40_r17_acc1, %step40_r17_shift2
  %step40_r17_p3 = getelementptr i8, ptr %step40_r17_ptr, i64 3
  %step40_r17_raw3 = load i8, ptr %step40_r17_p3, align 1
  %step40_r17_wide3 = zext i8 %step40_r17_raw3 to i64
  %step40_r17_shift3 = shl i64 %step40_r17_wide3, 24
  %step40_r17_acc3 = or i64 %step40_r17_acc2, %step40_r17_shift3
  %step40_r17_p4 = getelementptr i8, ptr %step40_r17_ptr, i64 4
  %step40_r17_raw4 = load i8, ptr %step40_r17_p4, align 1
  %step40_r17_wide4 = zext i8 %step40_r17_raw4 to i64
  %step40_r17_shift4 = shl i64 %step40_r17_wide4, 32
  %step40_r17_acc4 = or i64 %step40_r17_acc3, %step40_r17_shift4
  %step40_r17_p5 = getelementptr i8, ptr %step40_r17_ptr, i64 5
  %step40_r17_raw5 = load i8, ptr %step40_r17_p5, align 1
  %step40_r17_wide5 = zext i8 %step40_r17_raw5 to i64
  %step40_r17_shift5 = shl i64 %step40_r17_wide5, 40
  %step40_r17_acc5 = or i64 %step40_r17_acc4, %step40_r17_shift5
  %step40_r17_p6 = getelementptr i8, ptr %step40_r17_ptr, i64 6
  %step40_r17_raw6 = load i8, ptr %step40_r17_p6, align 1
  %step40_r17_wide6 = zext i8 %step40_r17_raw6 to i64
  %step40_r17_shift6 = shl i64 %step40_r17_wide6, 48
  %step40_r17_acc6 = or i64 %step40_r17_acc5, %step40_r17_shift6
  %step40_r17_p7 = getelementptr i8, ptr %step40_r17_ptr, i64 7
  %step40_r17_raw7 = load i8, ptr %step40_r17_p7, align 1
  %step40_r17_wide7 = zext i8 %step40_r17_raw7 to i64
  %step40_r17_shift7 = shl i64 %step40_r17_wide7, 56
  %step40_r17 = or i64 %step40_r17_acc6, %step40_r17_shift7
  %step40_r28_ptr = getelementptr i8, ptr %frame, i64 292
  %step40_r28_p0 = getelementptr i8, ptr %step40_r28_ptr, i64 0
  %step40_r28_raw0 = load i8, ptr %step40_r28_p0, align 1
  %step40_r28_wide0 = zext i8 %step40_r28_raw0 to i64
  %step40_r28_acc0 = or i64 0, %step40_r28_wide0
  %step40_r28_p1 = getelementptr i8, ptr %step40_r28_ptr, i64 1
  %step40_r28_raw1 = load i8, ptr %step40_r28_p1, align 1
  %step40_r28_wide1 = zext i8 %step40_r28_raw1 to i64
  %step40_r28_shift1 = shl i64 %step40_r28_wide1, 8
  %step40_r28_acc1 = or i64 %step40_r28_acc0, %step40_r28_shift1
  %step40_r28_p2 = getelementptr i8, ptr %step40_r28_ptr, i64 2
  %step40_r28_raw2 = load i8, ptr %step40_r28_p2, align 1
  %step40_r28_wide2 = zext i8 %step40_r28_raw2 to i64
  %step40_r28_shift2 = shl i64 %step40_r28_wide2, 16
  %step40_r28_acc2 = or i64 %step40_r28_acc1, %step40_r28_shift2
  %step40_r28_p3 = getelementptr i8, ptr %step40_r28_ptr, i64 3
  %step40_r28_raw3 = load i8, ptr %step40_r28_p3, align 1
  %step40_r28_wide3 = zext i8 %step40_r28_raw3 to i64
  %step40_r28_shift3 = shl i64 %step40_r28_wide3, 24
  %step40_r28_acc3 = or i64 %step40_r28_acc2, %step40_r28_shift3
  %step40_r28_p4 = getelementptr i8, ptr %step40_r28_ptr, i64 4
  %step40_r28_raw4 = load i8, ptr %step40_r28_p4, align 1
  %step40_r28_wide4 = zext i8 %step40_r28_raw4 to i64
  %step40_r28_shift4 = shl i64 %step40_r28_wide4, 32
  %step40_r28_acc4 = or i64 %step40_r28_acc3, %step40_r28_shift4
  %step40_r28_p5 = getelementptr i8, ptr %step40_r28_ptr, i64 5
  %step40_r28_raw5 = load i8, ptr %step40_r28_p5, align 1
  %step40_r28_wide5 = zext i8 %step40_r28_raw5 to i64
  %step40_r28_shift5 = shl i64 %step40_r28_wide5, 40
  %step40_r28_acc5 = or i64 %step40_r28_acc4, %step40_r28_shift5
  %step40_r28_p6 = getelementptr i8, ptr %step40_r28_ptr, i64 6
  %step40_r28_raw6 = load i8, ptr %step40_r28_p6, align 1
  %step40_r28_wide6 = zext i8 %step40_r28_raw6 to i64
  %step40_r28_shift6 = shl i64 %step40_r28_wide6, 48
  %step40_r28_acc6 = or i64 %step40_r28_acc5, %step40_r28_shift6
  %step40_r28_p7 = getelementptr i8, ptr %step40_r28_ptr, i64 7
  %step40_r28_raw7 = load i8, ptr %step40_r28_p7, align 1
  %step40_r28_wide7 = zext i8 %step40_r28_raw7 to i64
  %step40_r28_shift7 = shl i64 %step40_r28_wide7, 56
  %step40_r28 = or i64 %step40_r28_acc6, %step40_r28_shift7
  %ntmp20 = icmp ne i64 %step40_r28, 0
  br i1 %ntmp20, label %nestedok21, label %actor_failure
nestedok21:
  %step40_r29 = udiv i64 %step40_r17, %step40_r28
  %save40_r29_ptr = getelementptr i8, ptr %frame, i64 300
  %save40_r29_byte0 = trunc i64 %step40_r29 to i8
  %save40_r29_p0 = getelementptr i8, ptr %save40_r29_ptr, i64 0
  store i8 %save40_r29_byte0, ptr %save40_r29_p0, align 1
  %save40_r29_shift1 = lshr i64 %step40_r29, 8
  %save40_r29_byte1 = trunc i64 %save40_r29_shift1 to i8
  %save40_r29_p1 = getelementptr i8, ptr %save40_r29_ptr, i64 1
  store i8 %save40_r29_byte1, ptr %save40_r29_p1, align 1
  %save40_r29_shift2 = lshr i64 %step40_r29, 16
  %save40_r29_byte2 = trunc i64 %save40_r29_shift2 to i8
  %save40_r29_p2 = getelementptr i8, ptr %save40_r29_ptr, i64 2
  store i8 %save40_r29_byte2, ptr %save40_r29_p2, align 1
  %save40_r29_shift3 = lshr i64 %step40_r29, 24
  %save40_r29_byte3 = trunc i64 %save40_r29_shift3 to i8
  %save40_r29_p3 = getelementptr i8, ptr %save40_r29_ptr, i64 3
  store i8 %save40_r29_byte3, ptr %save40_r29_p3, align 1
  %save40_r29_shift4 = lshr i64 %step40_r29, 32
  %save40_r29_byte4 = trunc i64 %save40_r29_shift4 to i8
  %save40_r29_p4 = getelementptr i8, ptr %save40_r29_ptr, i64 4
  store i8 %save40_r29_byte4, ptr %save40_r29_p4, align 1
  %save40_r29_shift5 = lshr i64 %step40_r29, 40
  %save40_r29_byte5 = trunc i64 %save40_r29_shift5 to i8
  %save40_r29_p5 = getelementptr i8, ptr %save40_r29_ptr, i64 5
  store i8 %save40_r29_byte5, ptr %save40_r29_p5, align 1
  %save40_r29_shift6 = lshr i64 %step40_r29, 48
  %save40_r29_byte6 = trunc i64 %save40_r29_shift6 to i8
  %save40_r29_p6 = getelementptr i8, ptr %save40_r29_ptr, i64 6
  store i8 %save40_r29_byte6, ptr %save40_r29_p6, align 1
  %save40_r29_shift7 = lshr i64 %step40_r29, 56
  %save40_r29_byte7 = trunc i64 %save40_r29_shift7 to i8
  %save40_r29_p7 = getelementptr i8, ptr %save40_r29_ptr, i64 7
  store i8 %save40_r29_byte7, ptr %save40_r29_p7, align 1
  store i32 41, ptr %pc_ptr, align 1
  br label %dispatch
step41:
  %fuel41 = load i32, ptr %fuel, align 1
  %hasfuel41 = icmp ne i32 %fuel41, 0
  br i1 %hasfuel41, label %execute41, label %yield
execute41:
  %remaining41 = sub i32 %fuel41, 1
  store i32 %remaining41, ptr %fuel, align 1
  store i32 8, ptr %pred_ptr, align 1
  store i32 48, ptr %pc_ptr, align 1
  br label %dispatch
step42:
  %fuel42 = load i32, ptr %fuel, align 1
  %hasfuel42 = icmp ne i32 %fuel42, 0
  br i1 %hasfuel42, label %execute42, label %yield
execute42:
  %remaining42 = sub i32 %fuel42, 1
  store i32 %remaining42, ptr %fuel, align 1
  store i32 43, ptr %pc_ptr, align 1
  br label %dispatch
step43:
  %fuel43 = load i32, ptr %fuel, align 1
  %hasfuel43 = icmp ne i32 %fuel43, 0
  br i1 %hasfuel43, label %execute43, label %yield
execute43:
  %remaining43 = sub i32 %fuel43, 1
  store i32 %remaining43, ptr %fuel, align 1
  store i32 9, ptr %pred_ptr, align 1
  store i32 44, ptr %pc_ptr, align 1
  br label %dispatch
step44:
  %fuel44 = load i32, ptr %fuel, align 1
  %hasfuel44 = icmp ne i32 %fuel44, 0
  br i1 %hasfuel44, label %execute44, label %yield
execute44:
  %remaining44 = sub i32 %fuel44, 1
  store i32 %remaining44, ptr %fuel, align 1
  store i32 45, ptr %pc_ptr, align 1
  br label %dispatch
step45:
  %fuel45 = load i32, ptr %fuel, align 1
  %hasfuel45 = icmp ne i32 %fuel45, 0
  br i1 %hasfuel45, label %execute45, label %yield
execute45:
  %remaining45 = sub i32 %fuel45, 1
  store i32 %remaining45, ptr %fuel, align 1
  %step45_r30 = add i64 0, 7
  %save45_r30_ptr = getelementptr i8, ptr %frame, i64 308
  %save45_r30_byte0 = trunc i64 %step45_r30 to i8
  %save45_r30_p0 = getelementptr i8, ptr %save45_r30_ptr, i64 0
  store i8 %save45_r30_byte0, ptr %save45_r30_p0, align 1
  %save45_r30_shift1 = lshr i64 %step45_r30, 8
  %save45_r30_byte1 = trunc i64 %save45_r30_shift1 to i8
  %save45_r30_p1 = getelementptr i8, ptr %save45_r30_ptr, i64 1
  store i8 %save45_r30_byte1, ptr %save45_r30_p1, align 1
  %save45_r30_shift2 = lshr i64 %step45_r30, 16
  %save45_r30_byte2 = trunc i64 %save45_r30_shift2 to i8
  %save45_r30_p2 = getelementptr i8, ptr %save45_r30_ptr, i64 2
  store i8 %save45_r30_byte2, ptr %save45_r30_p2, align 1
  %save45_r30_shift3 = lshr i64 %step45_r30, 24
  %save45_r30_byte3 = trunc i64 %save45_r30_shift3 to i8
  %save45_r30_p3 = getelementptr i8, ptr %save45_r30_ptr, i64 3
  store i8 %save45_r30_byte3, ptr %save45_r30_p3, align 1
  %save45_r30_shift4 = lshr i64 %step45_r30, 32
  %save45_r30_byte4 = trunc i64 %save45_r30_shift4 to i8
  %save45_r30_p4 = getelementptr i8, ptr %save45_r30_ptr, i64 4
  store i8 %save45_r30_byte4, ptr %save45_r30_p4, align 1
  %save45_r30_shift5 = lshr i64 %step45_r30, 40
  %save45_r30_byte5 = trunc i64 %save45_r30_shift5 to i8
  %save45_r30_p5 = getelementptr i8, ptr %save45_r30_ptr, i64 5
  store i8 %save45_r30_byte5, ptr %save45_r30_p5, align 1
  %save45_r30_shift6 = lshr i64 %step45_r30, 48
  %save45_r30_byte6 = trunc i64 %save45_r30_shift6 to i8
  %save45_r30_p6 = getelementptr i8, ptr %save45_r30_ptr, i64 6
  store i8 %save45_r30_byte6, ptr %save45_r30_p6, align 1
  %save45_r30_shift7 = lshr i64 %step45_r30, 56
  %save45_r30_byte7 = trunc i64 %save45_r30_shift7 to i8
  %save45_r30_p7 = getelementptr i8, ptr %save45_r30_ptr, i64 7
  store i8 %save45_r30_byte7, ptr %save45_r30_p7, align 1
  store i32 46, ptr %pc_ptr, align 1
  br label %dispatch
step46:
  %fuel46 = load i32, ptr %fuel, align 1
  %hasfuel46 = icmp ne i32 %fuel46, 0
  br i1 %hasfuel46, label %execute46, label %yield
execute46:
  %remaining46 = sub i32 %fuel46, 1
  store i32 %remaining46, ptr %fuel, align 1
  %step46_r17_ptr = getelementptr i8, ptr %frame, i64 225
  %step46_r17_p0 = getelementptr i8, ptr %step46_r17_ptr, i64 0
  %step46_r17_raw0 = load i8, ptr %step46_r17_p0, align 1
  %step46_r17_wide0 = zext i8 %step46_r17_raw0 to i64
  %step46_r17_acc0 = or i64 0, %step46_r17_wide0
  %step46_r17_p1 = getelementptr i8, ptr %step46_r17_ptr, i64 1
  %step46_r17_raw1 = load i8, ptr %step46_r17_p1, align 1
  %step46_r17_wide1 = zext i8 %step46_r17_raw1 to i64
  %step46_r17_shift1 = shl i64 %step46_r17_wide1, 8
  %step46_r17_acc1 = or i64 %step46_r17_acc0, %step46_r17_shift1
  %step46_r17_p2 = getelementptr i8, ptr %step46_r17_ptr, i64 2
  %step46_r17_raw2 = load i8, ptr %step46_r17_p2, align 1
  %step46_r17_wide2 = zext i8 %step46_r17_raw2 to i64
  %step46_r17_shift2 = shl i64 %step46_r17_wide2, 16
  %step46_r17_acc2 = or i64 %step46_r17_acc1, %step46_r17_shift2
  %step46_r17_p3 = getelementptr i8, ptr %step46_r17_ptr, i64 3
  %step46_r17_raw3 = load i8, ptr %step46_r17_p3, align 1
  %step46_r17_wide3 = zext i8 %step46_r17_raw3 to i64
  %step46_r17_shift3 = shl i64 %step46_r17_wide3, 24
  %step46_r17_acc3 = or i64 %step46_r17_acc2, %step46_r17_shift3
  %step46_r17_p4 = getelementptr i8, ptr %step46_r17_ptr, i64 4
  %step46_r17_raw4 = load i8, ptr %step46_r17_p4, align 1
  %step46_r17_wide4 = zext i8 %step46_r17_raw4 to i64
  %step46_r17_shift4 = shl i64 %step46_r17_wide4, 32
  %step46_r17_acc4 = or i64 %step46_r17_acc3, %step46_r17_shift4
  %step46_r17_p5 = getelementptr i8, ptr %step46_r17_ptr, i64 5
  %step46_r17_raw5 = load i8, ptr %step46_r17_p5, align 1
  %step46_r17_wide5 = zext i8 %step46_r17_raw5 to i64
  %step46_r17_shift5 = shl i64 %step46_r17_wide5, 40
  %step46_r17_acc5 = or i64 %step46_r17_acc4, %step46_r17_shift5
  %step46_r17_p6 = getelementptr i8, ptr %step46_r17_ptr, i64 6
  %step46_r17_raw6 = load i8, ptr %step46_r17_p6, align 1
  %step46_r17_wide6 = zext i8 %step46_r17_raw6 to i64
  %step46_r17_shift6 = shl i64 %step46_r17_wide6, 48
  %step46_r17_acc6 = or i64 %step46_r17_acc5, %step46_r17_shift6
  %step46_r17_p7 = getelementptr i8, ptr %step46_r17_ptr, i64 7
  %step46_r17_raw7 = load i8, ptr %step46_r17_p7, align 1
  %step46_r17_wide7 = zext i8 %step46_r17_raw7 to i64
  %step46_r17_shift7 = shl i64 %step46_r17_wide7, 56
  %step46_r17 = or i64 %step46_r17_acc6, %step46_r17_shift7
  %step46_r30_ptr = getelementptr i8, ptr %frame, i64 308
  %step46_r30_p0 = getelementptr i8, ptr %step46_r30_ptr, i64 0
  %step46_r30_raw0 = load i8, ptr %step46_r30_p0, align 1
  %step46_r30_wide0 = zext i8 %step46_r30_raw0 to i64
  %step46_r30_acc0 = or i64 0, %step46_r30_wide0
  %step46_r30_p1 = getelementptr i8, ptr %step46_r30_ptr, i64 1
  %step46_r30_raw1 = load i8, ptr %step46_r30_p1, align 1
  %step46_r30_wide1 = zext i8 %step46_r30_raw1 to i64
  %step46_r30_shift1 = shl i64 %step46_r30_wide1, 8
  %step46_r30_acc1 = or i64 %step46_r30_acc0, %step46_r30_shift1
  %step46_r30_p2 = getelementptr i8, ptr %step46_r30_ptr, i64 2
  %step46_r30_raw2 = load i8, ptr %step46_r30_p2, align 1
  %step46_r30_wide2 = zext i8 %step46_r30_raw2 to i64
  %step46_r30_shift2 = shl i64 %step46_r30_wide2, 16
  %step46_r30_acc2 = or i64 %step46_r30_acc1, %step46_r30_shift2
  %step46_r30_p3 = getelementptr i8, ptr %step46_r30_ptr, i64 3
  %step46_r30_raw3 = load i8, ptr %step46_r30_p3, align 1
  %step46_r30_wide3 = zext i8 %step46_r30_raw3 to i64
  %step46_r30_shift3 = shl i64 %step46_r30_wide3, 24
  %step46_r30_acc3 = or i64 %step46_r30_acc2, %step46_r30_shift3
  %step46_r30_p4 = getelementptr i8, ptr %step46_r30_ptr, i64 4
  %step46_r30_raw4 = load i8, ptr %step46_r30_p4, align 1
  %step46_r30_wide4 = zext i8 %step46_r30_raw4 to i64
  %step46_r30_shift4 = shl i64 %step46_r30_wide4, 32
  %step46_r30_acc4 = or i64 %step46_r30_acc3, %step46_r30_shift4
  %step46_r30_p5 = getelementptr i8, ptr %step46_r30_ptr, i64 5
  %step46_r30_raw5 = load i8, ptr %step46_r30_p5, align 1
  %step46_r30_wide5 = zext i8 %step46_r30_raw5 to i64
  %step46_r30_shift5 = shl i64 %step46_r30_wide5, 40
  %step46_r30_acc5 = or i64 %step46_r30_acc4, %step46_r30_shift5
  %step46_r30_p6 = getelementptr i8, ptr %step46_r30_ptr, i64 6
  %step46_r30_raw6 = load i8, ptr %step46_r30_p6, align 1
  %step46_r30_wide6 = zext i8 %step46_r30_raw6 to i64
  %step46_r30_shift6 = shl i64 %step46_r30_wide6, 48
  %step46_r30_acc6 = or i64 %step46_r30_acc5, %step46_r30_shift6
  %step46_r30_p7 = getelementptr i8, ptr %step46_r30_ptr, i64 7
  %step46_r30_raw7 = load i8, ptr %step46_r30_p7, align 1
  %step46_r30_wide7 = zext i8 %step46_r30_raw7 to i64
  %step46_r30_shift7 = shl i64 %step46_r30_wide7, 56
  %step46_r30 = or i64 %step46_r30_acc6, %step46_r30_shift7
  %ntmp22 = call { i64, i1 } @llvm.uadd.with.overflow.i64(i64 %step46_r17, i64 %step46_r30)
  %step46_r31 = extractvalue { i64, i1 } %ntmp22, 0
  %ntmp23 = extractvalue { i64, i1 } %ntmp22, 1
  %ntmp24 = xor i1 %ntmp23, true
  br i1 %ntmp24, label %nestedok25, label %actor_failure
nestedok25:
  %save46_r31_ptr = getelementptr i8, ptr %frame, i64 316
  %save46_r31_byte0 = trunc i64 %step46_r31 to i8
  %save46_r31_p0 = getelementptr i8, ptr %save46_r31_ptr, i64 0
  store i8 %save46_r31_byte0, ptr %save46_r31_p0, align 1
  %save46_r31_shift1 = lshr i64 %step46_r31, 8
  %save46_r31_byte1 = trunc i64 %save46_r31_shift1 to i8
  %save46_r31_p1 = getelementptr i8, ptr %save46_r31_ptr, i64 1
  store i8 %save46_r31_byte1, ptr %save46_r31_p1, align 1
  %save46_r31_shift2 = lshr i64 %step46_r31, 16
  %save46_r31_byte2 = trunc i64 %save46_r31_shift2 to i8
  %save46_r31_p2 = getelementptr i8, ptr %save46_r31_ptr, i64 2
  store i8 %save46_r31_byte2, ptr %save46_r31_p2, align 1
  %save46_r31_shift3 = lshr i64 %step46_r31, 24
  %save46_r31_byte3 = trunc i64 %save46_r31_shift3 to i8
  %save46_r31_p3 = getelementptr i8, ptr %save46_r31_ptr, i64 3
  store i8 %save46_r31_byte3, ptr %save46_r31_p3, align 1
  %save46_r31_shift4 = lshr i64 %step46_r31, 32
  %save46_r31_byte4 = trunc i64 %save46_r31_shift4 to i8
  %save46_r31_p4 = getelementptr i8, ptr %save46_r31_ptr, i64 4
  store i8 %save46_r31_byte4, ptr %save46_r31_p4, align 1
  %save46_r31_shift5 = lshr i64 %step46_r31, 40
  %save46_r31_byte5 = trunc i64 %save46_r31_shift5 to i8
  %save46_r31_p5 = getelementptr i8, ptr %save46_r31_ptr, i64 5
  store i8 %save46_r31_byte5, ptr %save46_r31_p5, align 1
  %save46_r31_shift6 = lshr i64 %step46_r31, 48
  %save46_r31_byte6 = trunc i64 %save46_r31_shift6 to i8
  %save46_r31_p6 = getelementptr i8, ptr %save46_r31_ptr, i64 6
  store i8 %save46_r31_byte6, ptr %save46_r31_p6, align 1
  %save46_r31_shift7 = lshr i64 %step46_r31, 56
  %save46_r31_byte7 = trunc i64 %save46_r31_shift7 to i8
  %save46_r31_p7 = getelementptr i8, ptr %save46_r31_ptr, i64 7
  store i8 %save46_r31_byte7, ptr %save46_r31_p7, align 1
  store i32 47, ptr %pc_ptr, align 1
  br label %dispatch
step47:
  %fuel47 = load i32, ptr %fuel, align 1
  %hasfuel47 = icmp ne i32 %fuel47, 0
  br i1 %hasfuel47, label %execute47, label %yield
execute47:
  %remaining47 = sub i32 %fuel47, 1
  store i32 %remaining47, ptr %fuel, align 1
  store i32 10, ptr %pred_ptr, align 1
  store i32 48, ptr %pc_ptr, align 1
  br label %dispatch
step48:
  %fuel48 = load i32, ptr %fuel, align 1
  %hasfuel48 = icmp ne i32 %fuel48, 0
  br i1 %hasfuel48, label %execute48, label %yield
execute48:
  %remaining48 = sub i32 %fuel48, 1
  store i32 %remaining48, ptr %fuel, align 1
  %pred48 = load i32, ptr %pred_ptr, align 1
  switch i32 %pred48, label %actor_failure [ i32 4, label %phi48_from4 i32 6, label %phi48_from6 i32 8, label %phi48_from8 i32 10, label %phi48_from10 ]
phi48_from4:
  %phi48_4_old32_ptr = getelementptr i8, ptr %frame, i64 225
  %phi48_4_old32_p0 = getelementptr i8, ptr %phi48_4_old32_ptr, i64 0
  %phi48_4_old32_raw0 = load i8, ptr %phi48_4_old32_p0, align 1
  %phi48_4_old32_wide0 = zext i8 %phi48_4_old32_raw0 to i64
  %phi48_4_old32_acc0 = or i64 0, %phi48_4_old32_wide0
  %phi48_4_old32_p1 = getelementptr i8, ptr %phi48_4_old32_ptr, i64 1
  %phi48_4_old32_raw1 = load i8, ptr %phi48_4_old32_p1, align 1
  %phi48_4_old32_wide1 = zext i8 %phi48_4_old32_raw1 to i64
  %phi48_4_old32_shift1 = shl i64 %phi48_4_old32_wide1, 8
  %phi48_4_old32_acc1 = or i64 %phi48_4_old32_acc0, %phi48_4_old32_shift1
  %phi48_4_old32_p2 = getelementptr i8, ptr %phi48_4_old32_ptr, i64 2
  %phi48_4_old32_raw2 = load i8, ptr %phi48_4_old32_p2, align 1
  %phi48_4_old32_wide2 = zext i8 %phi48_4_old32_raw2 to i64
  %phi48_4_old32_shift2 = shl i64 %phi48_4_old32_wide2, 16
  %phi48_4_old32_acc2 = or i64 %phi48_4_old32_acc1, %phi48_4_old32_shift2
  %phi48_4_old32_p3 = getelementptr i8, ptr %phi48_4_old32_ptr, i64 3
  %phi48_4_old32_raw3 = load i8, ptr %phi48_4_old32_p3, align 1
  %phi48_4_old32_wide3 = zext i8 %phi48_4_old32_raw3 to i64
  %phi48_4_old32_shift3 = shl i64 %phi48_4_old32_wide3, 24
  %phi48_4_old32_acc3 = or i64 %phi48_4_old32_acc2, %phi48_4_old32_shift3
  %phi48_4_old32_p4 = getelementptr i8, ptr %phi48_4_old32_ptr, i64 4
  %phi48_4_old32_raw4 = load i8, ptr %phi48_4_old32_p4, align 1
  %phi48_4_old32_wide4 = zext i8 %phi48_4_old32_raw4 to i64
  %phi48_4_old32_shift4 = shl i64 %phi48_4_old32_wide4, 32
  %phi48_4_old32_acc4 = or i64 %phi48_4_old32_acc3, %phi48_4_old32_shift4
  %phi48_4_old32_p5 = getelementptr i8, ptr %phi48_4_old32_ptr, i64 5
  %phi48_4_old32_raw5 = load i8, ptr %phi48_4_old32_p5, align 1
  %phi48_4_old32_wide5 = zext i8 %phi48_4_old32_raw5 to i64
  %phi48_4_old32_shift5 = shl i64 %phi48_4_old32_wide5, 40
  %phi48_4_old32_acc5 = or i64 %phi48_4_old32_acc4, %phi48_4_old32_shift5
  %phi48_4_old32_p6 = getelementptr i8, ptr %phi48_4_old32_ptr, i64 6
  %phi48_4_old32_raw6 = load i8, ptr %phi48_4_old32_p6, align 1
  %phi48_4_old32_wide6 = zext i8 %phi48_4_old32_raw6 to i64
  %phi48_4_old32_shift6 = shl i64 %phi48_4_old32_wide6, 48
  %phi48_4_old32_acc6 = or i64 %phi48_4_old32_acc5, %phi48_4_old32_shift6
  %phi48_4_old32_p7 = getelementptr i8, ptr %phi48_4_old32_ptr, i64 7
  %phi48_4_old32_raw7 = load i8, ptr %phi48_4_old32_p7, align 1
  %phi48_4_old32_wide7 = zext i8 %phi48_4_old32_raw7 to i64
  %phi48_4_old32_shift7 = shl i64 %phi48_4_old32_wide7, 56
  %phi48_4_old32 = or i64 %phi48_4_old32_acc6, %phi48_4_old32_shift7
  %phi48_4_save32_ptr = getelementptr i8, ptr %frame, i64 324
  %phi48_4_save32_byte0 = trunc i64 %phi48_4_old32 to i8
  %phi48_4_save32_p0 = getelementptr i8, ptr %phi48_4_save32_ptr, i64 0
  store i8 %phi48_4_save32_byte0, ptr %phi48_4_save32_p0, align 1
  %phi48_4_save32_shift1 = lshr i64 %phi48_4_old32, 8
  %phi48_4_save32_byte1 = trunc i64 %phi48_4_save32_shift1 to i8
  %phi48_4_save32_p1 = getelementptr i8, ptr %phi48_4_save32_ptr, i64 1
  store i8 %phi48_4_save32_byte1, ptr %phi48_4_save32_p1, align 1
  %phi48_4_save32_shift2 = lshr i64 %phi48_4_old32, 16
  %phi48_4_save32_byte2 = trunc i64 %phi48_4_save32_shift2 to i8
  %phi48_4_save32_p2 = getelementptr i8, ptr %phi48_4_save32_ptr, i64 2
  store i8 %phi48_4_save32_byte2, ptr %phi48_4_save32_p2, align 1
  %phi48_4_save32_shift3 = lshr i64 %phi48_4_old32, 24
  %phi48_4_save32_byte3 = trunc i64 %phi48_4_save32_shift3 to i8
  %phi48_4_save32_p3 = getelementptr i8, ptr %phi48_4_save32_ptr, i64 3
  store i8 %phi48_4_save32_byte3, ptr %phi48_4_save32_p3, align 1
  %phi48_4_save32_shift4 = lshr i64 %phi48_4_old32, 32
  %phi48_4_save32_byte4 = trunc i64 %phi48_4_save32_shift4 to i8
  %phi48_4_save32_p4 = getelementptr i8, ptr %phi48_4_save32_ptr, i64 4
  store i8 %phi48_4_save32_byte4, ptr %phi48_4_save32_p4, align 1
  %phi48_4_save32_shift5 = lshr i64 %phi48_4_old32, 40
  %phi48_4_save32_byte5 = trunc i64 %phi48_4_save32_shift5 to i8
  %phi48_4_save32_p5 = getelementptr i8, ptr %phi48_4_save32_ptr, i64 5
  store i8 %phi48_4_save32_byte5, ptr %phi48_4_save32_p5, align 1
  %phi48_4_save32_shift6 = lshr i64 %phi48_4_old32, 48
  %phi48_4_save32_byte6 = trunc i64 %phi48_4_save32_shift6 to i8
  %phi48_4_save32_p6 = getelementptr i8, ptr %phi48_4_save32_ptr, i64 6
  store i8 %phi48_4_save32_byte6, ptr %phi48_4_save32_p6, align 1
  %phi48_4_save32_shift7 = lshr i64 %phi48_4_old32, 56
  %phi48_4_save32_byte7 = trunc i64 %phi48_4_save32_shift7 to i8
  %phi48_4_save32_p7 = getelementptr i8, ptr %phi48_4_save32_ptr, i64 7
  store i8 %phi48_4_save32_byte7, ptr %phi48_4_save32_p7, align 1
  store i32 49, ptr %pc_ptr, align 1
  br label %dispatch
phi48_from6:
  %phi48_6_old32_ptr = getelementptr i8, ptr %frame, i64 275
  %phi48_6_old32_p0 = getelementptr i8, ptr %phi48_6_old32_ptr, i64 0
  %phi48_6_old32_raw0 = load i8, ptr %phi48_6_old32_p0, align 1
  %phi48_6_old32_wide0 = zext i8 %phi48_6_old32_raw0 to i64
  %phi48_6_old32_acc0 = or i64 0, %phi48_6_old32_wide0
  %phi48_6_old32_p1 = getelementptr i8, ptr %phi48_6_old32_ptr, i64 1
  %phi48_6_old32_raw1 = load i8, ptr %phi48_6_old32_p1, align 1
  %phi48_6_old32_wide1 = zext i8 %phi48_6_old32_raw1 to i64
  %phi48_6_old32_shift1 = shl i64 %phi48_6_old32_wide1, 8
  %phi48_6_old32_acc1 = or i64 %phi48_6_old32_acc0, %phi48_6_old32_shift1
  %phi48_6_old32_p2 = getelementptr i8, ptr %phi48_6_old32_ptr, i64 2
  %phi48_6_old32_raw2 = load i8, ptr %phi48_6_old32_p2, align 1
  %phi48_6_old32_wide2 = zext i8 %phi48_6_old32_raw2 to i64
  %phi48_6_old32_shift2 = shl i64 %phi48_6_old32_wide2, 16
  %phi48_6_old32_acc2 = or i64 %phi48_6_old32_acc1, %phi48_6_old32_shift2
  %phi48_6_old32_p3 = getelementptr i8, ptr %phi48_6_old32_ptr, i64 3
  %phi48_6_old32_raw3 = load i8, ptr %phi48_6_old32_p3, align 1
  %phi48_6_old32_wide3 = zext i8 %phi48_6_old32_raw3 to i64
  %phi48_6_old32_shift3 = shl i64 %phi48_6_old32_wide3, 24
  %phi48_6_old32_acc3 = or i64 %phi48_6_old32_acc2, %phi48_6_old32_shift3
  %phi48_6_old32_p4 = getelementptr i8, ptr %phi48_6_old32_ptr, i64 4
  %phi48_6_old32_raw4 = load i8, ptr %phi48_6_old32_p4, align 1
  %phi48_6_old32_wide4 = zext i8 %phi48_6_old32_raw4 to i64
  %phi48_6_old32_shift4 = shl i64 %phi48_6_old32_wide4, 32
  %phi48_6_old32_acc4 = or i64 %phi48_6_old32_acc3, %phi48_6_old32_shift4
  %phi48_6_old32_p5 = getelementptr i8, ptr %phi48_6_old32_ptr, i64 5
  %phi48_6_old32_raw5 = load i8, ptr %phi48_6_old32_p5, align 1
  %phi48_6_old32_wide5 = zext i8 %phi48_6_old32_raw5 to i64
  %phi48_6_old32_shift5 = shl i64 %phi48_6_old32_wide5, 40
  %phi48_6_old32_acc5 = or i64 %phi48_6_old32_acc4, %phi48_6_old32_shift5
  %phi48_6_old32_p6 = getelementptr i8, ptr %phi48_6_old32_ptr, i64 6
  %phi48_6_old32_raw6 = load i8, ptr %phi48_6_old32_p6, align 1
  %phi48_6_old32_wide6 = zext i8 %phi48_6_old32_raw6 to i64
  %phi48_6_old32_shift6 = shl i64 %phi48_6_old32_wide6, 48
  %phi48_6_old32_acc6 = or i64 %phi48_6_old32_acc5, %phi48_6_old32_shift6
  %phi48_6_old32_p7 = getelementptr i8, ptr %phi48_6_old32_ptr, i64 7
  %phi48_6_old32_raw7 = load i8, ptr %phi48_6_old32_p7, align 1
  %phi48_6_old32_wide7 = zext i8 %phi48_6_old32_raw7 to i64
  %phi48_6_old32_shift7 = shl i64 %phi48_6_old32_wide7, 56
  %phi48_6_old32 = or i64 %phi48_6_old32_acc6, %phi48_6_old32_shift7
  %phi48_6_save32_ptr = getelementptr i8, ptr %frame, i64 324
  %phi48_6_save32_byte0 = trunc i64 %phi48_6_old32 to i8
  %phi48_6_save32_p0 = getelementptr i8, ptr %phi48_6_save32_ptr, i64 0
  store i8 %phi48_6_save32_byte0, ptr %phi48_6_save32_p0, align 1
  %phi48_6_save32_shift1 = lshr i64 %phi48_6_old32, 8
  %phi48_6_save32_byte1 = trunc i64 %phi48_6_save32_shift1 to i8
  %phi48_6_save32_p1 = getelementptr i8, ptr %phi48_6_save32_ptr, i64 1
  store i8 %phi48_6_save32_byte1, ptr %phi48_6_save32_p1, align 1
  %phi48_6_save32_shift2 = lshr i64 %phi48_6_old32, 16
  %phi48_6_save32_byte2 = trunc i64 %phi48_6_save32_shift2 to i8
  %phi48_6_save32_p2 = getelementptr i8, ptr %phi48_6_save32_ptr, i64 2
  store i8 %phi48_6_save32_byte2, ptr %phi48_6_save32_p2, align 1
  %phi48_6_save32_shift3 = lshr i64 %phi48_6_old32, 24
  %phi48_6_save32_byte3 = trunc i64 %phi48_6_save32_shift3 to i8
  %phi48_6_save32_p3 = getelementptr i8, ptr %phi48_6_save32_ptr, i64 3
  store i8 %phi48_6_save32_byte3, ptr %phi48_6_save32_p3, align 1
  %phi48_6_save32_shift4 = lshr i64 %phi48_6_old32, 32
  %phi48_6_save32_byte4 = trunc i64 %phi48_6_save32_shift4 to i8
  %phi48_6_save32_p4 = getelementptr i8, ptr %phi48_6_save32_ptr, i64 4
  store i8 %phi48_6_save32_byte4, ptr %phi48_6_save32_p4, align 1
  %phi48_6_save32_shift5 = lshr i64 %phi48_6_old32, 40
  %phi48_6_save32_byte5 = trunc i64 %phi48_6_save32_shift5 to i8
  %phi48_6_save32_p5 = getelementptr i8, ptr %phi48_6_save32_ptr, i64 5
  store i8 %phi48_6_save32_byte5, ptr %phi48_6_save32_p5, align 1
  %phi48_6_save32_shift6 = lshr i64 %phi48_6_old32, 48
  %phi48_6_save32_byte6 = trunc i64 %phi48_6_save32_shift6 to i8
  %phi48_6_save32_p6 = getelementptr i8, ptr %phi48_6_save32_ptr, i64 6
  store i8 %phi48_6_save32_byte6, ptr %phi48_6_save32_p6, align 1
  %phi48_6_save32_shift7 = lshr i64 %phi48_6_old32, 56
  %phi48_6_save32_byte7 = trunc i64 %phi48_6_save32_shift7 to i8
  %phi48_6_save32_p7 = getelementptr i8, ptr %phi48_6_save32_ptr, i64 7
  store i8 %phi48_6_save32_byte7, ptr %phi48_6_save32_p7, align 1
  store i32 49, ptr %pc_ptr, align 1
  br label %dispatch
phi48_from8:
  %phi48_8_old32_ptr = getelementptr i8, ptr %frame, i64 300
  %phi48_8_old32_p0 = getelementptr i8, ptr %phi48_8_old32_ptr, i64 0
  %phi48_8_old32_raw0 = load i8, ptr %phi48_8_old32_p0, align 1
  %phi48_8_old32_wide0 = zext i8 %phi48_8_old32_raw0 to i64
  %phi48_8_old32_acc0 = or i64 0, %phi48_8_old32_wide0
  %phi48_8_old32_p1 = getelementptr i8, ptr %phi48_8_old32_ptr, i64 1
  %phi48_8_old32_raw1 = load i8, ptr %phi48_8_old32_p1, align 1
  %phi48_8_old32_wide1 = zext i8 %phi48_8_old32_raw1 to i64
  %phi48_8_old32_shift1 = shl i64 %phi48_8_old32_wide1, 8
  %phi48_8_old32_acc1 = or i64 %phi48_8_old32_acc0, %phi48_8_old32_shift1
  %phi48_8_old32_p2 = getelementptr i8, ptr %phi48_8_old32_ptr, i64 2
  %phi48_8_old32_raw2 = load i8, ptr %phi48_8_old32_p2, align 1
  %phi48_8_old32_wide2 = zext i8 %phi48_8_old32_raw2 to i64
  %phi48_8_old32_shift2 = shl i64 %phi48_8_old32_wide2, 16
  %phi48_8_old32_acc2 = or i64 %phi48_8_old32_acc1, %phi48_8_old32_shift2
  %phi48_8_old32_p3 = getelementptr i8, ptr %phi48_8_old32_ptr, i64 3
  %phi48_8_old32_raw3 = load i8, ptr %phi48_8_old32_p3, align 1
  %phi48_8_old32_wide3 = zext i8 %phi48_8_old32_raw3 to i64
  %phi48_8_old32_shift3 = shl i64 %phi48_8_old32_wide3, 24
  %phi48_8_old32_acc3 = or i64 %phi48_8_old32_acc2, %phi48_8_old32_shift3
  %phi48_8_old32_p4 = getelementptr i8, ptr %phi48_8_old32_ptr, i64 4
  %phi48_8_old32_raw4 = load i8, ptr %phi48_8_old32_p4, align 1
  %phi48_8_old32_wide4 = zext i8 %phi48_8_old32_raw4 to i64
  %phi48_8_old32_shift4 = shl i64 %phi48_8_old32_wide4, 32
  %phi48_8_old32_acc4 = or i64 %phi48_8_old32_acc3, %phi48_8_old32_shift4
  %phi48_8_old32_p5 = getelementptr i8, ptr %phi48_8_old32_ptr, i64 5
  %phi48_8_old32_raw5 = load i8, ptr %phi48_8_old32_p5, align 1
  %phi48_8_old32_wide5 = zext i8 %phi48_8_old32_raw5 to i64
  %phi48_8_old32_shift5 = shl i64 %phi48_8_old32_wide5, 40
  %phi48_8_old32_acc5 = or i64 %phi48_8_old32_acc4, %phi48_8_old32_shift5
  %phi48_8_old32_p6 = getelementptr i8, ptr %phi48_8_old32_ptr, i64 6
  %phi48_8_old32_raw6 = load i8, ptr %phi48_8_old32_p6, align 1
  %phi48_8_old32_wide6 = zext i8 %phi48_8_old32_raw6 to i64
  %phi48_8_old32_shift6 = shl i64 %phi48_8_old32_wide6, 48
  %phi48_8_old32_acc6 = or i64 %phi48_8_old32_acc5, %phi48_8_old32_shift6
  %phi48_8_old32_p7 = getelementptr i8, ptr %phi48_8_old32_ptr, i64 7
  %phi48_8_old32_raw7 = load i8, ptr %phi48_8_old32_p7, align 1
  %phi48_8_old32_wide7 = zext i8 %phi48_8_old32_raw7 to i64
  %phi48_8_old32_shift7 = shl i64 %phi48_8_old32_wide7, 56
  %phi48_8_old32 = or i64 %phi48_8_old32_acc6, %phi48_8_old32_shift7
  %phi48_8_save32_ptr = getelementptr i8, ptr %frame, i64 324
  %phi48_8_save32_byte0 = trunc i64 %phi48_8_old32 to i8
  %phi48_8_save32_p0 = getelementptr i8, ptr %phi48_8_save32_ptr, i64 0
  store i8 %phi48_8_save32_byte0, ptr %phi48_8_save32_p0, align 1
  %phi48_8_save32_shift1 = lshr i64 %phi48_8_old32, 8
  %phi48_8_save32_byte1 = trunc i64 %phi48_8_save32_shift1 to i8
  %phi48_8_save32_p1 = getelementptr i8, ptr %phi48_8_save32_ptr, i64 1
  store i8 %phi48_8_save32_byte1, ptr %phi48_8_save32_p1, align 1
  %phi48_8_save32_shift2 = lshr i64 %phi48_8_old32, 16
  %phi48_8_save32_byte2 = trunc i64 %phi48_8_save32_shift2 to i8
  %phi48_8_save32_p2 = getelementptr i8, ptr %phi48_8_save32_ptr, i64 2
  store i8 %phi48_8_save32_byte2, ptr %phi48_8_save32_p2, align 1
  %phi48_8_save32_shift3 = lshr i64 %phi48_8_old32, 24
  %phi48_8_save32_byte3 = trunc i64 %phi48_8_save32_shift3 to i8
  %phi48_8_save32_p3 = getelementptr i8, ptr %phi48_8_save32_ptr, i64 3
  store i8 %phi48_8_save32_byte3, ptr %phi48_8_save32_p3, align 1
  %phi48_8_save32_shift4 = lshr i64 %phi48_8_old32, 32
  %phi48_8_save32_byte4 = trunc i64 %phi48_8_save32_shift4 to i8
  %phi48_8_save32_p4 = getelementptr i8, ptr %phi48_8_save32_ptr, i64 4
  store i8 %phi48_8_save32_byte4, ptr %phi48_8_save32_p4, align 1
  %phi48_8_save32_shift5 = lshr i64 %phi48_8_old32, 40
  %phi48_8_save32_byte5 = trunc i64 %phi48_8_save32_shift5 to i8
  %phi48_8_save32_p5 = getelementptr i8, ptr %phi48_8_save32_ptr, i64 5
  store i8 %phi48_8_save32_byte5, ptr %phi48_8_save32_p5, align 1
  %phi48_8_save32_shift6 = lshr i64 %phi48_8_old32, 48
  %phi48_8_save32_byte6 = trunc i64 %phi48_8_save32_shift6 to i8
  %phi48_8_save32_p6 = getelementptr i8, ptr %phi48_8_save32_ptr, i64 6
  store i8 %phi48_8_save32_byte6, ptr %phi48_8_save32_p6, align 1
  %phi48_8_save32_shift7 = lshr i64 %phi48_8_old32, 56
  %phi48_8_save32_byte7 = trunc i64 %phi48_8_save32_shift7 to i8
  %phi48_8_save32_p7 = getelementptr i8, ptr %phi48_8_save32_ptr, i64 7
  store i8 %phi48_8_save32_byte7, ptr %phi48_8_save32_p7, align 1
  store i32 49, ptr %pc_ptr, align 1
  br label %dispatch
phi48_from10:
  %phi48_10_old32_ptr = getelementptr i8, ptr %frame, i64 316
  %phi48_10_old32_p0 = getelementptr i8, ptr %phi48_10_old32_ptr, i64 0
  %phi48_10_old32_raw0 = load i8, ptr %phi48_10_old32_p0, align 1
  %phi48_10_old32_wide0 = zext i8 %phi48_10_old32_raw0 to i64
  %phi48_10_old32_acc0 = or i64 0, %phi48_10_old32_wide0
  %phi48_10_old32_p1 = getelementptr i8, ptr %phi48_10_old32_ptr, i64 1
  %phi48_10_old32_raw1 = load i8, ptr %phi48_10_old32_p1, align 1
  %phi48_10_old32_wide1 = zext i8 %phi48_10_old32_raw1 to i64
  %phi48_10_old32_shift1 = shl i64 %phi48_10_old32_wide1, 8
  %phi48_10_old32_acc1 = or i64 %phi48_10_old32_acc0, %phi48_10_old32_shift1
  %phi48_10_old32_p2 = getelementptr i8, ptr %phi48_10_old32_ptr, i64 2
  %phi48_10_old32_raw2 = load i8, ptr %phi48_10_old32_p2, align 1
  %phi48_10_old32_wide2 = zext i8 %phi48_10_old32_raw2 to i64
  %phi48_10_old32_shift2 = shl i64 %phi48_10_old32_wide2, 16
  %phi48_10_old32_acc2 = or i64 %phi48_10_old32_acc1, %phi48_10_old32_shift2
  %phi48_10_old32_p3 = getelementptr i8, ptr %phi48_10_old32_ptr, i64 3
  %phi48_10_old32_raw3 = load i8, ptr %phi48_10_old32_p3, align 1
  %phi48_10_old32_wide3 = zext i8 %phi48_10_old32_raw3 to i64
  %phi48_10_old32_shift3 = shl i64 %phi48_10_old32_wide3, 24
  %phi48_10_old32_acc3 = or i64 %phi48_10_old32_acc2, %phi48_10_old32_shift3
  %phi48_10_old32_p4 = getelementptr i8, ptr %phi48_10_old32_ptr, i64 4
  %phi48_10_old32_raw4 = load i8, ptr %phi48_10_old32_p4, align 1
  %phi48_10_old32_wide4 = zext i8 %phi48_10_old32_raw4 to i64
  %phi48_10_old32_shift4 = shl i64 %phi48_10_old32_wide4, 32
  %phi48_10_old32_acc4 = or i64 %phi48_10_old32_acc3, %phi48_10_old32_shift4
  %phi48_10_old32_p5 = getelementptr i8, ptr %phi48_10_old32_ptr, i64 5
  %phi48_10_old32_raw5 = load i8, ptr %phi48_10_old32_p5, align 1
  %phi48_10_old32_wide5 = zext i8 %phi48_10_old32_raw5 to i64
  %phi48_10_old32_shift5 = shl i64 %phi48_10_old32_wide5, 40
  %phi48_10_old32_acc5 = or i64 %phi48_10_old32_acc4, %phi48_10_old32_shift5
  %phi48_10_old32_p6 = getelementptr i8, ptr %phi48_10_old32_ptr, i64 6
  %phi48_10_old32_raw6 = load i8, ptr %phi48_10_old32_p6, align 1
  %phi48_10_old32_wide6 = zext i8 %phi48_10_old32_raw6 to i64
  %phi48_10_old32_shift6 = shl i64 %phi48_10_old32_wide6, 48
  %phi48_10_old32_acc6 = or i64 %phi48_10_old32_acc5, %phi48_10_old32_shift6
  %phi48_10_old32_p7 = getelementptr i8, ptr %phi48_10_old32_ptr, i64 7
  %phi48_10_old32_raw7 = load i8, ptr %phi48_10_old32_p7, align 1
  %phi48_10_old32_wide7 = zext i8 %phi48_10_old32_raw7 to i64
  %phi48_10_old32_shift7 = shl i64 %phi48_10_old32_wide7, 56
  %phi48_10_old32 = or i64 %phi48_10_old32_acc6, %phi48_10_old32_shift7
  %phi48_10_save32_ptr = getelementptr i8, ptr %frame, i64 324
  %phi48_10_save32_byte0 = trunc i64 %phi48_10_old32 to i8
  %phi48_10_save32_p0 = getelementptr i8, ptr %phi48_10_save32_ptr, i64 0
  store i8 %phi48_10_save32_byte0, ptr %phi48_10_save32_p0, align 1
  %phi48_10_save32_shift1 = lshr i64 %phi48_10_old32, 8
  %phi48_10_save32_byte1 = trunc i64 %phi48_10_save32_shift1 to i8
  %phi48_10_save32_p1 = getelementptr i8, ptr %phi48_10_save32_ptr, i64 1
  store i8 %phi48_10_save32_byte1, ptr %phi48_10_save32_p1, align 1
  %phi48_10_save32_shift2 = lshr i64 %phi48_10_old32, 16
  %phi48_10_save32_byte2 = trunc i64 %phi48_10_save32_shift2 to i8
  %phi48_10_save32_p2 = getelementptr i8, ptr %phi48_10_save32_ptr, i64 2
  store i8 %phi48_10_save32_byte2, ptr %phi48_10_save32_p2, align 1
  %phi48_10_save32_shift3 = lshr i64 %phi48_10_old32, 24
  %phi48_10_save32_byte3 = trunc i64 %phi48_10_save32_shift3 to i8
  %phi48_10_save32_p3 = getelementptr i8, ptr %phi48_10_save32_ptr, i64 3
  store i8 %phi48_10_save32_byte3, ptr %phi48_10_save32_p3, align 1
  %phi48_10_save32_shift4 = lshr i64 %phi48_10_old32, 32
  %phi48_10_save32_byte4 = trunc i64 %phi48_10_save32_shift4 to i8
  %phi48_10_save32_p4 = getelementptr i8, ptr %phi48_10_save32_ptr, i64 4
  store i8 %phi48_10_save32_byte4, ptr %phi48_10_save32_p4, align 1
  %phi48_10_save32_shift5 = lshr i64 %phi48_10_old32, 40
  %phi48_10_save32_byte5 = trunc i64 %phi48_10_save32_shift5 to i8
  %phi48_10_save32_p5 = getelementptr i8, ptr %phi48_10_save32_ptr, i64 5
  store i8 %phi48_10_save32_byte5, ptr %phi48_10_save32_p5, align 1
  %phi48_10_save32_shift6 = lshr i64 %phi48_10_old32, 48
  %phi48_10_save32_byte6 = trunc i64 %phi48_10_save32_shift6 to i8
  %phi48_10_save32_p6 = getelementptr i8, ptr %phi48_10_save32_ptr, i64 6
  store i8 %phi48_10_save32_byte6, ptr %phi48_10_save32_p6, align 1
  %phi48_10_save32_shift7 = lshr i64 %phi48_10_old32, 56
  %phi48_10_save32_byte7 = trunc i64 %phi48_10_save32_shift7 to i8
  %phi48_10_save32_p7 = getelementptr i8, ptr %phi48_10_save32_ptr, i64 7
  store i8 %phi48_10_save32_byte7, ptr %phi48_10_save32_p7, align 1
  store i32 49, ptr %pc_ptr, align 1
  br label %dispatch
step49:
  %fuel49 = load i32, ptr %fuel, align 1
  %hasfuel49 = icmp ne i32 %fuel49, 0
  br i1 %hasfuel49, label %execute49, label %yield
execute49:
  %remaining49 = sub i32 %fuel49, 1
  store i32 %remaining49, ptr %fuel, align 1
  %step49_r9_ptr = getelementptr i8, ptr %frame, i64 168
  %step49_r9_p0 = getelementptr i8, ptr %step49_r9_ptr, i64 0
  %step49_r9_raw0 = load i8, ptr %step49_r9_p0, align 1
  %step49_r9_wide0 = zext i8 %step49_r9_raw0 to i64
  %step49_r9_acc0 = or i64 0, %step49_r9_wide0
  %step49_r9_p1 = getelementptr i8, ptr %step49_r9_ptr, i64 1
  %step49_r9_raw1 = load i8, ptr %step49_r9_p1, align 1
  %step49_r9_wide1 = zext i8 %step49_r9_raw1 to i64
  %step49_r9_shift1 = shl i64 %step49_r9_wide1, 8
  %step49_r9_acc1 = or i64 %step49_r9_acc0, %step49_r9_shift1
  %step49_r9_p2 = getelementptr i8, ptr %step49_r9_ptr, i64 2
  %step49_r9_raw2 = load i8, ptr %step49_r9_p2, align 1
  %step49_r9_wide2 = zext i8 %step49_r9_raw2 to i64
  %step49_r9_shift2 = shl i64 %step49_r9_wide2, 16
  %step49_r9_acc2 = or i64 %step49_r9_acc1, %step49_r9_shift2
  %step49_r9_p3 = getelementptr i8, ptr %step49_r9_ptr, i64 3
  %step49_r9_raw3 = load i8, ptr %step49_r9_p3, align 1
  %step49_r9_wide3 = zext i8 %step49_r9_raw3 to i64
  %step49_r9_shift3 = shl i64 %step49_r9_wide3, 24
  %step49_r9_acc3 = or i64 %step49_r9_acc2, %step49_r9_shift3
  %step49_r9_p4 = getelementptr i8, ptr %step49_r9_ptr, i64 4
  %step49_r9_raw4 = load i8, ptr %step49_r9_p4, align 1
  %step49_r9_wide4 = zext i8 %step49_r9_raw4 to i64
  %step49_r9_shift4 = shl i64 %step49_r9_wide4, 32
  %step49_r9_acc4 = or i64 %step49_r9_acc3, %step49_r9_shift4
  %step49_r9_p5 = getelementptr i8, ptr %step49_r9_ptr, i64 5
  %step49_r9_raw5 = load i8, ptr %step49_r9_p5, align 1
  %step49_r9_wide5 = zext i8 %step49_r9_raw5 to i64
  %step49_r9_shift5 = shl i64 %step49_r9_wide5, 40
  %step49_r9_acc5 = or i64 %step49_r9_acc4, %step49_r9_shift5
  %step49_r9_p6 = getelementptr i8, ptr %step49_r9_ptr, i64 6
  %step49_r9_raw6 = load i8, ptr %step49_r9_p6, align 1
  %step49_r9_wide6 = zext i8 %step49_r9_raw6 to i64
  %step49_r9_shift6 = shl i64 %step49_r9_wide6, 48
  %step49_r9_acc6 = or i64 %step49_r9_acc5, %step49_r9_shift6
  %step49_r9_p7 = getelementptr i8, ptr %step49_r9_ptr, i64 7
  %step49_r9_raw7 = load i8, ptr %step49_r9_p7, align 1
  %step49_r9_wide7 = zext i8 %step49_r9_raw7 to i64
  %step49_r9_shift7 = shl i64 %step49_r9_wide7, 56
  %step49_r9 = or i64 %step49_r9_acc6, %step49_r9_shift7
  %step49_r32_ptr = getelementptr i8, ptr %frame, i64 324
  %step49_r32_p0 = getelementptr i8, ptr %step49_r32_ptr, i64 0
  %step49_r32_raw0 = load i8, ptr %step49_r32_p0, align 1
  %step49_r32_wide0 = zext i8 %step49_r32_raw0 to i64
  %step49_r32_acc0 = or i64 0, %step49_r32_wide0
  %step49_r32_p1 = getelementptr i8, ptr %step49_r32_ptr, i64 1
  %step49_r32_raw1 = load i8, ptr %step49_r32_p1, align 1
  %step49_r32_wide1 = zext i8 %step49_r32_raw1 to i64
  %step49_r32_shift1 = shl i64 %step49_r32_wide1, 8
  %step49_r32_acc1 = or i64 %step49_r32_acc0, %step49_r32_shift1
  %step49_r32_p2 = getelementptr i8, ptr %step49_r32_ptr, i64 2
  %step49_r32_raw2 = load i8, ptr %step49_r32_p2, align 1
  %step49_r32_wide2 = zext i8 %step49_r32_raw2 to i64
  %step49_r32_shift2 = shl i64 %step49_r32_wide2, 16
  %step49_r32_acc2 = or i64 %step49_r32_acc1, %step49_r32_shift2
  %step49_r32_p3 = getelementptr i8, ptr %step49_r32_ptr, i64 3
  %step49_r32_raw3 = load i8, ptr %step49_r32_p3, align 1
  %step49_r32_wide3 = zext i8 %step49_r32_raw3 to i64
  %step49_r32_shift3 = shl i64 %step49_r32_wide3, 24
  %step49_r32_acc3 = or i64 %step49_r32_acc2, %step49_r32_shift3
  %step49_r32_p4 = getelementptr i8, ptr %step49_r32_ptr, i64 4
  %step49_r32_raw4 = load i8, ptr %step49_r32_p4, align 1
  %step49_r32_wide4 = zext i8 %step49_r32_raw4 to i64
  %step49_r32_shift4 = shl i64 %step49_r32_wide4, 32
  %step49_r32_acc4 = or i64 %step49_r32_acc3, %step49_r32_shift4
  %step49_r32_p5 = getelementptr i8, ptr %step49_r32_ptr, i64 5
  %step49_r32_raw5 = load i8, ptr %step49_r32_p5, align 1
  %step49_r32_wide5 = zext i8 %step49_r32_raw5 to i64
  %step49_r32_shift5 = shl i64 %step49_r32_wide5, 40
  %step49_r32_acc5 = or i64 %step49_r32_acc4, %step49_r32_shift5
  %step49_r32_p6 = getelementptr i8, ptr %step49_r32_ptr, i64 6
  %step49_r32_raw6 = load i8, ptr %step49_r32_p6, align 1
  %step49_r32_wide6 = zext i8 %step49_r32_raw6 to i64
  %step49_r32_shift6 = shl i64 %step49_r32_wide6, 48
  %step49_r32_acc6 = or i64 %step49_r32_acc5, %step49_r32_shift6
  %step49_r32_p7 = getelementptr i8, ptr %step49_r32_ptr, i64 7
  %step49_r32_raw7 = load i8, ptr %step49_r32_p7, align 1
  %step49_r32_wide7 = zext i8 %step49_r32_raw7 to i64
  %step49_r32_shift7 = shl i64 %step49_r32_wide7, 56
  %step49_r32 = or i64 %step49_r32_acc6, %step49_r32_shift7
  %ntmp26 = call { i64, i1 } @llvm.uadd.with.overflow.i64(i64 %step49_r9, i64 %step49_r32)
  %step49_r33 = extractvalue { i64, i1 } %ntmp26, 0
  %ntmp27 = extractvalue { i64, i1 } %ntmp26, 1
  %ntmp28 = xor i1 %ntmp27, true
  br i1 %ntmp28, label %nestedok29, label %actor_failure
nestedok29:
  %save49_r33_ptr = getelementptr i8, ptr %frame, i64 332
  %save49_r33_byte0 = trunc i64 %step49_r33 to i8
  %save49_r33_p0 = getelementptr i8, ptr %save49_r33_ptr, i64 0
  store i8 %save49_r33_byte0, ptr %save49_r33_p0, align 1
  %save49_r33_shift1 = lshr i64 %step49_r33, 8
  %save49_r33_byte1 = trunc i64 %save49_r33_shift1 to i8
  %save49_r33_p1 = getelementptr i8, ptr %save49_r33_ptr, i64 1
  store i8 %save49_r33_byte1, ptr %save49_r33_p1, align 1
  %save49_r33_shift2 = lshr i64 %step49_r33, 16
  %save49_r33_byte2 = trunc i64 %save49_r33_shift2 to i8
  %save49_r33_p2 = getelementptr i8, ptr %save49_r33_ptr, i64 2
  store i8 %save49_r33_byte2, ptr %save49_r33_p2, align 1
  %save49_r33_shift3 = lshr i64 %step49_r33, 24
  %save49_r33_byte3 = trunc i64 %save49_r33_shift3 to i8
  %save49_r33_p3 = getelementptr i8, ptr %save49_r33_ptr, i64 3
  store i8 %save49_r33_byte3, ptr %save49_r33_p3, align 1
  %save49_r33_shift4 = lshr i64 %step49_r33, 32
  %save49_r33_byte4 = trunc i64 %save49_r33_shift4 to i8
  %save49_r33_p4 = getelementptr i8, ptr %save49_r33_ptr, i64 4
  store i8 %save49_r33_byte4, ptr %save49_r33_p4, align 1
  %save49_r33_shift5 = lshr i64 %step49_r33, 40
  %save49_r33_byte5 = trunc i64 %save49_r33_shift5 to i8
  %save49_r33_p5 = getelementptr i8, ptr %save49_r33_ptr, i64 5
  store i8 %save49_r33_byte5, ptr %save49_r33_p5, align 1
  %save49_r33_shift6 = lshr i64 %step49_r33, 48
  %save49_r33_byte6 = trunc i64 %save49_r33_shift6 to i8
  %save49_r33_p6 = getelementptr i8, ptr %save49_r33_ptr, i64 6
  store i8 %save49_r33_byte6, ptr %save49_r33_p6, align 1
  %save49_r33_shift7 = lshr i64 %step49_r33, 56
  %save49_r33_byte7 = trunc i64 %save49_r33_shift7 to i8
  %save49_r33_p7 = getelementptr i8, ptr %save49_r33_ptr, i64 7
  store i8 %save49_r33_byte7, ptr %save49_r33_p7, align 1
  store i32 50, ptr %pc_ptr, align 1
  br label %dispatch
step50:
  %fuel50 = load i32, ptr %fuel, align 1
  %hasfuel50 = icmp ne i32 %fuel50, 0
  br i1 %hasfuel50, label %execute50, label %yield
execute50:
  %remaining50 = sub i32 %fuel50, 1
  store i32 %remaining50, ptr %fuel, align 1
  %step50_r34 = add i64 0, 1
  %save50_r34_ptr = getelementptr i8, ptr %frame, i64 340
  %save50_r34_byte0 = trunc i64 %step50_r34 to i8
  %save50_r34_p0 = getelementptr i8, ptr %save50_r34_ptr, i64 0
  store i8 %save50_r34_byte0, ptr %save50_r34_p0, align 1
  %save50_r34_shift1 = lshr i64 %step50_r34, 8
  %save50_r34_byte1 = trunc i64 %save50_r34_shift1 to i8
  %save50_r34_p1 = getelementptr i8, ptr %save50_r34_ptr, i64 1
  store i8 %save50_r34_byte1, ptr %save50_r34_p1, align 1
  %save50_r34_shift2 = lshr i64 %step50_r34, 16
  %save50_r34_byte2 = trunc i64 %save50_r34_shift2 to i8
  %save50_r34_p2 = getelementptr i8, ptr %save50_r34_ptr, i64 2
  store i8 %save50_r34_byte2, ptr %save50_r34_p2, align 1
  %save50_r34_shift3 = lshr i64 %step50_r34, 24
  %save50_r34_byte3 = trunc i64 %save50_r34_shift3 to i8
  %save50_r34_p3 = getelementptr i8, ptr %save50_r34_ptr, i64 3
  store i8 %save50_r34_byte3, ptr %save50_r34_p3, align 1
  %save50_r34_shift4 = lshr i64 %step50_r34, 32
  %save50_r34_byte4 = trunc i64 %save50_r34_shift4 to i8
  %save50_r34_p4 = getelementptr i8, ptr %save50_r34_ptr, i64 4
  store i8 %save50_r34_byte4, ptr %save50_r34_p4, align 1
  %save50_r34_shift5 = lshr i64 %step50_r34, 40
  %save50_r34_byte5 = trunc i64 %save50_r34_shift5 to i8
  %save50_r34_p5 = getelementptr i8, ptr %save50_r34_ptr, i64 5
  store i8 %save50_r34_byte5, ptr %save50_r34_p5, align 1
  %save50_r34_shift6 = lshr i64 %step50_r34, 48
  %save50_r34_byte6 = trunc i64 %save50_r34_shift6 to i8
  %save50_r34_p6 = getelementptr i8, ptr %save50_r34_ptr, i64 6
  store i8 %save50_r34_byte6, ptr %save50_r34_p6, align 1
  %save50_r34_shift7 = lshr i64 %step50_r34, 56
  %save50_r34_byte7 = trunc i64 %save50_r34_shift7 to i8
  %save50_r34_p7 = getelementptr i8, ptr %save50_r34_ptr, i64 7
  store i8 %save50_r34_byte7, ptr %save50_r34_p7, align 1
  store i32 51, ptr %pc_ptr, align 1
  br label %dispatch
step51:
  %fuel51 = load i32, ptr %fuel, align 1
  %hasfuel51 = icmp ne i32 %fuel51, 0
  br i1 %hasfuel51, label %execute51, label %yield
execute51:
  %remaining51 = sub i32 %fuel51, 1
  store i32 %remaining51, ptr %fuel, align 1
  %step51_r6_ptr = getelementptr i8, ptr %frame, i64 144
  %step51_r6_p0 = getelementptr i8, ptr %step51_r6_ptr, i64 0
  %step51_r6_raw0 = load i8, ptr %step51_r6_p0, align 1
  %step51_r6_wide0 = zext i8 %step51_r6_raw0 to i64
  %step51_r6_acc0 = or i64 0, %step51_r6_wide0
  %step51_r6_p1 = getelementptr i8, ptr %step51_r6_ptr, i64 1
  %step51_r6_raw1 = load i8, ptr %step51_r6_p1, align 1
  %step51_r6_wide1 = zext i8 %step51_r6_raw1 to i64
  %step51_r6_shift1 = shl i64 %step51_r6_wide1, 8
  %step51_r6_acc1 = or i64 %step51_r6_acc0, %step51_r6_shift1
  %step51_r6_p2 = getelementptr i8, ptr %step51_r6_ptr, i64 2
  %step51_r6_raw2 = load i8, ptr %step51_r6_p2, align 1
  %step51_r6_wide2 = zext i8 %step51_r6_raw2 to i64
  %step51_r6_shift2 = shl i64 %step51_r6_wide2, 16
  %step51_r6_acc2 = or i64 %step51_r6_acc1, %step51_r6_shift2
  %step51_r6_p3 = getelementptr i8, ptr %step51_r6_ptr, i64 3
  %step51_r6_raw3 = load i8, ptr %step51_r6_p3, align 1
  %step51_r6_wide3 = zext i8 %step51_r6_raw3 to i64
  %step51_r6_shift3 = shl i64 %step51_r6_wide3, 24
  %step51_r6_acc3 = or i64 %step51_r6_acc2, %step51_r6_shift3
  %step51_r6_p4 = getelementptr i8, ptr %step51_r6_ptr, i64 4
  %step51_r6_raw4 = load i8, ptr %step51_r6_p4, align 1
  %step51_r6_wide4 = zext i8 %step51_r6_raw4 to i64
  %step51_r6_shift4 = shl i64 %step51_r6_wide4, 32
  %step51_r6_acc4 = or i64 %step51_r6_acc3, %step51_r6_shift4
  %step51_r6_p5 = getelementptr i8, ptr %step51_r6_ptr, i64 5
  %step51_r6_raw5 = load i8, ptr %step51_r6_p5, align 1
  %step51_r6_wide5 = zext i8 %step51_r6_raw5 to i64
  %step51_r6_shift5 = shl i64 %step51_r6_wide5, 40
  %step51_r6_acc5 = or i64 %step51_r6_acc4, %step51_r6_shift5
  %step51_r6_p6 = getelementptr i8, ptr %step51_r6_ptr, i64 6
  %step51_r6_raw6 = load i8, ptr %step51_r6_p6, align 1
  %step51_r6_wide6 = zext i8 %step51_r6_raw6 to i64
  %step51_r6_shift6 = shl i64 %step51_r6_wide6, 48
  %step51_r6_acc6 = or i64 %step51_r6_acc5, %step51_r6_shift6
  %step51_r6_p7 = getelementptr i8, ptr %step51_r6_ptr, i64 7
  %step51_r6_raw7 = load i8, ptr %step51_r6_p7, align 1
  %step51_r6_wide7 = zext i8 %step51_r6_raw7 to i64
  %step51_r6_shift7 = shl i64 %step51_r6_wide7, 56
  %step51_r6 = or i64 %step51_r6_acc6, %step51_r6_shift7
  %step51_r34_ptr = getelementptr i8, ptr %frame, i64 340
  %step51_r34_p0 = getelementptr i8, ptr %step51_r34_ptr, i64 0
  %step51_r34_raw0 = load i8, ptr %step51_r34_p0, align 1
  %step51_r34_wide0 = zext i8 %step51_r34_raw0 to i64
  %step51_r34_acc0 = or i64 0, %step51_r34_wide0
  %step51_r34_p1 = getelementptr i8, ptr %step51_r34_ptr, i64 1
  %step51_r34_raw1 = load i8, ptr %step51_r34_p1, align 1
  %step51_r34_wide1 = zext i8 %step51_r34_raw1 to i64
  %step51_r34_shift1 = shl i64 %step51_r34_wide1, 8
  %step51_r34_acc1 = or i64 %step51_r34_acc0, %step51_r34_shift1
  %step51_r34_p2 = getelementptr i8, ptr %step51_r34_ptr, i64 2
  %step51_r34_raw2 = load i8, ptr %step51_r34_p2, align 1
  %step51_r34_wide2 = zext i8 %step51_r34_raw2 to i64
  %step51_r34_shift2 = shl i64 %step51_r34_wide2, 16
  %step51_r34_acc2 = or i64 %step51_r34_acc1, %step51_r34_shift2
  %step51_r34_p3 = getelementptr i8, ptr %step51_r34_ptr, i64 3
  %step51_r34_raw3 = load i8, ptr %step51_r34_p3, align 1
  %step51_r34_wide3 = zext i8 %step51_r34_raw3 to i64
  %step51_r34_shift3 = shl i64 %step51_r34_wide3, 24
  %step51_r34_acc3 = or i64 %step51_r34_acc2, %step51_r34_shift3
  %step51_r34_p4 = getelementptr i8, ptr %step51_r34_ptr, i64 4
  %step51_r34_raw4 = load i8, ptr %step51_r34_p4, align 1
  %step51_r34_wide4 = zext i8 %step51_r34_raw4 to i64
  %step51_r34_shift4 = shl i64 %step51_r34_wide4, 32
  %step51_r34_acc4 = or i64 %step51_r34_acc3, %step51_r34_shift4
  %step51_r34_p5 = getelementptr i8, ptr %step51_r34_ptr, i64 5
  %step51_r34_raw5 = load i8, ptr %step51_r34_p5, align 1
  %step51_r34_wide5 = zext i8 %step51_r34_raw5 to i64
  %step51_r34_shift5 = shl i64 %step51_r34_wide5, 40
  %step51_r34_acc5 = or i64 %step51_r34_acc4, %step51_r34_shift5
  %step51_r34_p6 = getelementptr i8, ptr %step51_r34_ptr, i64 6
  %step51_r34_raw6 = load i8, ptr %step51_r34_p6, align 1
  %step51_r34_wide6 = zext i8 %step51_r34_raw6 to i64
  %step51_r34_shift6 = shl i64 %step51_r34_wide6, 48
  %step51_r34_acc6 = or i64 %step51_r34_acc5, %step51_r34_shift6
  %step51_r34_p7 = getelementptr i8, ptr %step51_r34_ptr, i64 7
  %step51_r34_raw7 = load i8, ptr %step51_r34_p7, align 1
  %step51_r34_wide7 = zext i8 %step51_r34_raw7 to i64
  %step51_r34_shift7 = shl i64 %step51_r34_wide7, 56
  %step51_r34 = or i64 %step51_r34_acc6, %step51_r34_shift7
  %ntmp30 = call { i64, i1 } @llvm.uadd.with.overflow.i64(i64 %step51_r6, i64 %step51_r34)
  %step51_r35 = extractvalue { i64, i1 } %ntmp30, 0
  %ntmp31 = extractvalue { i64, i1 } %ntmp30, 1
  %ntmp32 = xor i1 %ntmp31, true
  br i1 %ntmp32, label %nestedok33, label %actor_failure
nestedok33:
  %save51_r35_ptr = getelementptr i8, ptr %frame, i64 348
  %save51_r35_byte0 = trunc i64 %step51_r35 to i8
  %save51_r35_p0 = getelementptr i8, ptr %save51_r35_ptr, i64 0
  store i8 %save51_r35_byte0, ptr %save51_r35_p0, align 1
  %save51_r35_shift1 = lshr i64 %step51_r35, 8
  %save51_r35_byte1 = trunc i64 %save51_r35_shift1 to i8
  %save51_r35_p1 = getelementptr i8, ptr %save51_r35_ptr, i64 1
  store i8 %save51_r35_byte1, ptr %save51_r35_p1, align 1
  %save51_r35_shift2 = lshr i64 %step51_r35, 16
  %save51_r35_byte2 = trunc i64 %save51_r35_shift2 to i8
  %save51_r35_p2 = getelementptr i8, ptr %save51_r35_ptr, i64 2
  store i8 %save51_r35_byte2, ptr %save51_r35_p2, align 1
  %save51_r35_shift3 = lshr i64 %step51_r35, 24
  %save51_r35_byte3 = trunc i64 %save51_r35_shift3 to i8
  %save51_r35_p3 = getelementptr i8, ptr %save51_r35_ptr, i64 3
  store i8 %save51_r35_byte3, ptr %save51_r35_p3, align 1
  %save51_r35_shift4 = lshr i64 %step51_r35, 32
  %save51_r35_byte4 = trunc i64 %save51_r35_shift4 to i8
  %save51_r35_p4 = getelementptr i8, ptr %save51_r35_ptr, i64 4
  store i8 %save51_r35_byte4, ptr %save51_r35_p4, align 1
  %save51_r35_shift5 = lshr i64 %step51_r35, 40
  %save51_r35_byte5 = trunc i64 %save51_r35_shift5 to i8
  %save51_r35_p5 = getelementptr i8, ptr %save51_r35_ptr, i64 5
  store i8 %save51_r35_byte5, ptr %save51_r35_p5, align 1
  %save51_r35_shift6 = lshr i64 %step51_r35, 48
  %save51_r35_byte6 = trunc i64 %save51_r35_shift6 to i8
  %save51_r35_p6 = getelementptr i8, ptr %save51_r35_ptr, i64 6
  store i8 %save51_r35_byte6, ptr %save51_r35_p6, align 1
  %save51_r35_shift7 = lshr i64 %step51_r35, 56
  %save51_r35_byte7 = trunc i64 %save51_r35_shift7 to i8
  %save51_r35_p7 = getelementptr i8, ptr %save51_r35_ptr, i64 7
  store i8 %save51_r35_byte7, ptr %save51_r35_p7, align 1
  store i32 52, ptr %pc_ptr, align 1
  br label %dispatch
step52:
  %fuel52 = load i32, ptr %fuel, align 1
  %hasfuel52 = icmp ne i32 %fuel52, 0
  br i1 %hasfuel52, label %execute52, label %yield
execute52:
  %remaining52 = sub i32 %fuel52, 1
  store i32 %remaining52, ptr %fuel, align 1
  store i32 11, ptr %pred_ptr, align 1
  store i32 5, ptr %pc_ptr, align 1
  br label %dispatch
yield:
  store i32 1, ptr %status_ptr, align 1
  ret i32 1
actor_failure:
  store i32 4294967294, ptr %pc_ptr, align 1
  store i32 3, ptr %status_ptr, align 1
  ret i32 2
invalid_frame:
  ret i32 3
}
