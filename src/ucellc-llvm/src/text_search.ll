declare ptr @memchr(ptr, i32, i64)

; Caller has checked that the pattern fits. Search only valid start offsets.
; Empty patterns match at zero, and both inputs may contain NUL bytes.
define internal i64 @.ucell.text.find(ptr %text, i64 %length, ptr %needle, i64 %size) {
entry:
  %empty = icmp eq i64 %size, 0
  br i1 %empty, label %empty_match, label %prepare
empty_match:
  ret i64 0
prepare:
  %last = sub i64 %length, %size
  %starts = add i64 %last, 1
  %first = load i8, ptr %needle, align 1
  %byte = zext i8 %first to i32
  %first_start = call ptr @memchr(ptr %text, i32 %byte, i64 %starts)
  %absent = icmp eq ptr %first_start, null
  br i1 %absent, label %missing, label %found_byte
found_byte:
  %text_addr = ptrtoint ptr %text to i64
  %address = ptrtoint ptr %first_start to i64
  %first_offset = sub i64 %address, %text_addr
  %single = icmp eq i64 %size, 1
  br i1 %single, label %single_match, label %compare
single_match:
  ret i64 %first_offset
compare:
  ; Search a dense run in the same loop, without a library call for every
  ; repeated first byte. The first memchr skips impossible leading offsets.
  %position = phi i64 [ %first_offset, %found_byte ], [ %next, %advance ]
  %candidate = getelementptr i8, ptr %text, i64 %position
  %equal = call i32 @memcmp(ptr %candidate, ptr %needle, i64 %size)
  %matches = icmp eq i32 %equal, 0
  br i1 %matches, label %match, label %advance
advance:
  %next = add i64 %position, 1
  %more = icmp ult i64 %next, %starts
  br i1 %more, label %compare, label %missing
match:
  ret i64 %position
missing:
  ret i64 -1
}
