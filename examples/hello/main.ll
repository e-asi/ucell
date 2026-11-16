; ucell early MIR/LLVM i64/u64/bool prototype
declare void @llvm.trap()
declare { i64, i1 } @llvm.sadd.with.overflow.i64(i64,i64)
declare { i64, i1 } @llvm.ssub.with.overflow.i64(i64,i64)
declare { i64, i1 } @llvm.smul.with.overflow.i64(i64,i64)
declare { i64, i1 } @llvm.uadd.with.overflow.i64(i64,i64)
declare { i64, i1 } @llvm.usub.with.overflow.i64(i64,i64)
declare { i64, i1 } @llvm.umul.with.overflow.i64(i64,i64)
declare i32 @printf(ptr, ...)
define i64 @ucell_add(i64 %arg0, i64 %arg1) {
bb0:
  %ucell_budget = alloca i64
  store i64 1000000, ptr %ucell_budget
  %slot0 = alloca i64
  %slot1 = alloca i64
  store i64 %arg0, ptr %slot0
  store i64 %arg1, ptr %slot1
  %r0 = load i64, ptr %slot0
  %r1 = load i64, ptr %slot1
  %tmp0 = call { i64, i1 } @llvm.sadd.with.overflow.i64(i64 %r0, i64 %r1)
  %r2 = extractvalue { i64, i1 } %tmp0, 0
  %tmp1 = extractvalue { i64, i1 } %tmp0, 1
  br i1 %tmp1, label %trap2, label %ok2
trap2:
  call void @llvm.trap()
  unreachable
ok2:
  ret i64 %r2
}
define i64 @ucell_main() {
bb0:
  %ucell_budget = alloca i64
  store i64 1000000, ptr %ucell_budget
  %slot0 = alloca i64
  %r0 = add i64 0, 20
  %r1 = add i64 0, 22
  %r2 = call i64 @ucell_add(i64 %r0, i64 %r1)
  store i64 %r2, ptr %slot0
  %r3 = load i64, ptr %slot0
  %r4 = add i64 0, 42
  %tmp0 = call { i64, i1 } @llvm.ssub.with.overflow.i64(i64 %r3, i64 %r4)
  %r5 = extractvalue { i64, i1 } %tmp0, 0
  %tmp1 = extractvalue { i64, i1 } %tmp0, 1
  br i1 %tmp1, label %trap2, label %ok2
trap2:
  call void @llvm.trap()
  unreachable
ok2:
  ret i64 %r5
}
define i32 @main() {
entry:
  %result = call i64 @ucell_main()
  %status = trunc i64 %result to i32
  ret i32 %status
}
