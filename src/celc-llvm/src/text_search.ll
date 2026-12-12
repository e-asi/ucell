declare ptr @memchr(ptr, i32, i64)

; Caller has checked that the pattern fits. Search only valid start offsets.
; Empty patterns match at zero, and both inputs may contain NUL bytes.
define internal i64 @.cel.text.find(ptr %text, i64 %length, ptr %needle, i64 %size) {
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
  %single = icmp eq i64 %size, 1
  %text_addr = ptrtoint ptr %text to i64
  %tail_needle = getelementptr i8, ptr %needle, i64 1
  %tail_len = sub i64 %size, 1
  br label %search
search:
  %pos = phi i64 [ 0, %prepare ], [ %next, %advance ]
  %scan_ptr = getelementptr i8, ptr %text, i64 %pos
  %rem = sub i64 %starts, %pos
  %hit = call ptr @memchr(ptr %scan_ptr, i32 %byte, i64 %rem)
  %absent = icmp eq ptr %hit, null
  br i1 %absent, label %missing, label %found_byte
found_byte:
  %address = ptrtoint ptr %hit to i64
  %offset = sub i64 %address, %text_addr
  br i1 %single, label %match, label %compare
compare:
  %tail_cand = getelementptr i8, ptr %hit, i64 1
  %equal = call i32 @memcmp(ptr %tail_cand, ptr %tail_needle, i64 %tail_len)
  %matches = icmp eq i32 %equal, 0
  br i1 %matches, label %match, label %advance
advance:
  %next = add i64 %offset, 1
  %more = icmp ult i64 %next, %starts
  br i1 %more, label %search, label %missing
match:
  ret i64 %offset
missing:
  ret i64 -1
}
