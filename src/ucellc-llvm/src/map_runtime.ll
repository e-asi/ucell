; Private synchronous AOT Map storage.
; Header: refs, live length, capacity | ((used + 1) << 32) for indexed maps.
; Dense/legacy maps have zero high bits and used == live length.
; Entries start at byte 24. Indexed maps append a hash table (u32 slots),
; a Fenwick tree (u32 counts), then one occupancy byte per entry.
; Hash slots: zero = empty, -1 = deleted, otherwise entry index + 1.
@.ucell.map.small_limit = private constant i64 __SMALL_MAP_LIMIT__

define internal i64 @.ucell.map.length(ptr %map, i64 %stride) {
entry:
  %nonnull = icmp ne ptr %map, null
  br i1 %nonnull, label %check, label %bad
check:
  %lenp = getelementptr i8, ptr %map, i64 8
  %len = load i64, ptr %lenp, align 8
  %capp = getelementptr i8, ptr %map, i64 16
  %header = load i64, ptr %capp, align 8
  %cap = and i64 %header, 4294967295
  %mark = lshr i64 %header, 32
  %indexed = icmp ne i64 %mark, 0
  %last = sub i64 %mark, 1
  %used = select i1 %indexed, i64 %last, i64 %len
  %pair = call { i64, i1 } @llvm.umul.with.overflow.i64(i64 %cap, i64 %stride)
  %bytes = extractvalue { i64, i1 } %pair, 0
  %overflow = extractvalue { i64, i1 } %pair, 1
  %nooverflow = xor i1 %overflow, true
  %len_ok = icmp ule i64 %len, %used
  %used_ok = icmp ule i64 %used, %cap
  %cap_ok = icmp ule i64 %cap, __MAX_MAP_ITEMS__
  %bytes_ok = icmp ule i64 %bytes, __MAX_HEAP_BYTES__
  %a0 = and i1 %len_ok, %used_ok
  %a = and i1 %a0, %nooverflow
  %b = and i1 %cap_ok, %bytes_ok
  %valid = and i1 %a, %b
  br i1 %valid, label %done, label %bad
done:
  ret i64 %len
bad:
  call void @llvm.trap()
  unreachable
}

define internal i64 @.ucell.map.header(ptr %map) alwaysinline {
entry:
  %p = getelementptr i8, ptr %map, i64 16
  %header = load i64, ptr %p, align 8
  ret i64 %header
}

define internal i64 @.ucell.map.used(i64 %header, i64 %len) alwaysinline {
entry:
  %mark = lshr i64 %header, 32
  %indexed = icmp ne i64 %mark, 0
  %physical = sub i64 %mark, 1
  %used = select i1 %indexed, i64 %physical, i64 %len
  ret i64 %used
}

define internal i64 @.ucell.map.buckets(i64 %cap) alwaysinline {
entry:
  ; Always return 2 * next_power_of_two(cap), independent of __MAX_MAP_ITEMS__,
  ; so hash probing (& (count - 1)) and Rust MapStorage::read agree for all capacities.
  %rounded = call i64 @.ucell.heap.vec.storage(i64 %cap, i64 536870912)
  %count = shl i64 %rounded, 1
  ret i64 %count
}

define internal ptr @.ucell.map.slots(ptr %map, i64 %cap, i64 %stride) alwaysinline {
entry:
  %bytes = mul i64 %cap, %stride
  %offset = add i64 %bytes, 24
  %slots = getelementptr i8, ptr %map, i64 %offset
  ret ptr %slots
}

define internal ptr @.ucell.map.ranks(ptr %map, i64 %cap, i64 %stride) alwaysinline {
entry:
  %slots = call ptr @.ucell.map.slots(ptr %map, i64 %cap, i64 %stride)
  %count = call i64 @.ucell.map.buckets(i64 %cap)
  %ranks = getelementptr i32, ptr %slots, i64 %count
  ret ptr %ranks
}

define internal i1 @.ucell.map.active(ptr %map, i64 %header, i64 %stride, i64 %index) {
entry:
  %indexed = icmp ugt i64 %header, 4294967295
  br i1 %indexed, label %read, label %dense
read:
  %cap = and i64 %header, 4294967295
  %ranks = call ptr @.ucell.map.ranks(ptr %map, i64 %cap, i64 %stride)
  %flags = getelementptr i32, ptr %ranks, i64 %cap
  %p = getelementptr i8, ptr %flags, i64 %index
  %flag = load i8, ptr %p, align 1
  %active = icmp ne i8 %flag, 0
  ret i1 %active
dense:
  ret i1 true
}

define internal ptr @.ucell.map.entry(ptr %map, i64 %stride, i64 %index) alwaysinline {
entry:
  %offset = mul i64 %index, %stride
  %start = add i64 %offset, 24
  %p = getelementptr i8, ptr %map, i64 %start
  ret ptr %p
}

define internal i64 @.ucell.map.read_key(ptr %row, i64 %key_offset, i32 %kind) alwaysinline {
entry:
  %p = getelementptr i8, ptr %row, i64 %key_offset
  %boolean = icmp eq i32 %kind, 2
  br i1 %boolean, label %byte, label %wide
byte:
  %value = load i8, ptr %p, align 1
  %extended = zext i8 %value to i64
  ret i64 %extended
wide:
  %word = load i64, ptr %p, align 1
  ret i64 %word
}

define internal i1 @.ucell.map.equal(i64 %left, i64 %right, i32 %kind) {
entry:
  %same = icmp eq i64 %left, %right
  %bytes = icmp eq i32 %kind, 1
  %different = xor i1 %same, true
  %compare = and i1 %bytes, %different
  br i1 %compare, label %lengths, label %done
done:
  ret i1 %same
lengths:
  %a = inttoptr i64 %left to ptr
  %b = inttoptr i64 %right to ptr
  %alen = call i64 @.ucell.heap.length(ptr %a, i64 1, i64 __MAX_HEAP_BYTES__)
  %blen = call i64 @.ucell.heap.length(ptr %b, i64 1, i64 __MAX_HEAP_BYTES__)
  %fits = icmp eq i64 %alen, %blen
  br i1 %fits, label %content, label %miss
content:
  %adata = getelementptr i8, ptr %a, i64 24
  %bdata = getelementptr i8, ptr %b, i64 24
  %comparison = call i32 @memcmp(ptr %adata, ptr %bdata, i64 %alen)
  %equal = icmp eq i32 %comparison, 0
  ret i1 %equal
miss:
  ret i1 false
}

define internal i64 @.ucell.map.hash(i64 %key, i32 %kind, ptr %map) {
entry:
  ; Each allocation supplies a process-local seed. Copies rebuild slots.
  %seed = ptrtoint ptr %map to i64
  %initial = xor i64 %seed, 14695981039346656037
  %text = icmp eq i32 %kind, 1
  br i1 %text, label %string, label %scalar
scalar:
  %word = xor i64 %key, %seed
  br label %mix
string:
  %p = inttoptr i64 %key to ptr
  %len = call i64 @.ucell.heap.length(ptr %p, i64 1, i64 __MAX_HEAP_BYTES__)
  %data = getelementptr i8, ptr %p, i64 24
  br label %bytes
bytes:
  %i = phi i64 [ 0, %string ], [ %next, %byte ]
  %acc = phi i64 [ %initial, %string ], [ %hashed, %byte ]
  %active = icmp ult i64 %i, %len
  br i1 %active, label %byte, label %mix
byte:
  %address = getelementptr i8, ptr %data, i64 %i
  %raw = load i8, ptr %address, align 1
  %value = zext i8 %raw to i64
  %combined = xor i64 %acc, %value
  %hashed = mul i64 %combined, 1099511628211
  %next = add i64 %i, 1
  br label %bytes
mix:
  %bits = phi i64 [ %word, %scalar ], [ %acc, %bytes ]
  %shr1 = lshr i64 %bits, 30
  %xor1 = xor i64 %bits, %shr1
  %mul1 = mul i64 %xor1, 13787848793156543929
  %shr2 = lshr i64 %mul1, 27
  %xor2 = xor i64 %mul1, %shr2
  %mul2 = mul i64 %xor2, 10723151780598845931
  %shr3 = lshr i64 %mul2, 31
  %hash = xor i64 %mul2, %shr3
  ret i64 %hash
}

define internal { i64, i64 } @.ucell.map.find(ptr %map, i64 %len, i64 %stride, i64 %key_offset, i32 %kind, i64 %key) {
entry:
  %header = call i64 @.ucell.map.header(ptr %map)
  %indexed = icmp ugt i64 %header, 4294967295
  br i1 %indexed, label %hash, label %linear
linear:
  %i = phi i64 [ 0, %entry ], [ %next, %different ]
  %valid = icmp ult i64 %i, %len
  br i1 %valid, label %compare, label %miss_dense
compare:
  %dense_entry = call ptr @.ucell.map.entry(ptr %map, i64 %stride, i64 %i)
  %dense_key = call i64 @.ucell.map.read_key(ptr %dense_entry, i64 %key_offset, i32 %kind)
  %same = call i1 @.ucell.map.equal(i64 %dense_key, i64 %key, i32 %kind)
  br i1 %same, label %hit_dense, label %different
different:
  %next = add i64 %i, 1
  br label %linear
hit_dense:
  %hit = insertvalue { i64, i64 } { i64 -1, i64 -1 }, i64 %i, 0
  ret { i64, i64 } %hit
miss_dense:
  ret { i64, i64 } { i64 -1, i64 -1 }
hash:
  %cap = and i64 %header, 4294967295
  %slots = call ptr @.ucell.map.slots(ptr %map, i64 %cap, i64 %stride)
  %count = call i64 @.ucell.map.buckets(i64 %cap)
  %mask = sub i64 %count, 1
  %h = call i64 @.ucell.map.hash(i64 %key, i32 %kind, ptr %map)
  %first = and i64 %h, %mask
  br label %probe
probe:
  %bucket = phi i64 [ %first, %hash ], [ %wrapped, %advance ]
  %deleted = phi i64 [ -1, %hash ], [ %remember, %advance ]
  %slot = getelementptr i32, ptr %slots, i64 %bucket
  %encoded = load i32, ptr %slot, align 1
  switch i32 %encoded, label %match [ i32 0, label %miss_hash
                                     i32 -1, label %tombstone ]
tombstone:
  %first_deleted = icmp eq i64 %deleted, -1
  %saved = select i1 %first_deleted, i64 %bucket, i64 %deleted
  br label %advance
match:
  %plus = zext i32 %encoded to i64
  %position = sub i64 %plus, 1
  %found_entry = call ptr @.ucell.map.entry(ptr %map, i64 %stride, i64 %position)
  %candidate = call i64 @.ucell.map.read_key(ptr %found_entry, i64 %key_offset, i32 %kind)
  %equal = call i1 @.ucell.map.equal(i64 %candidate, i64 %key, i32 %kind)
  br i1 %equal, label %hit_hash, label %advance
advance:
  %remember = phi i64 [ %saved, %tombstone ], [ %deleted, %match ]
  %following = add i64 %bucket, 1
  %wrapped = and i64 %following, %mask
  br label %probe
hit_hash:
  %pair = insertvalue { i64, i64 } poison, i64 %position, 0
  %result = insertvalue { i64, i64 } %pair, i64 %bucket, 1
  ret { i64, i64 } %result
miss_hash:
  %none = icmp eq i64 %deleted, -1
  %insert = select i1 %none, i64 %bucket, i64 %deleted
  %miss = insertvalue { i64, i64 } { i64 -1, i64 -1 }, i64 %insert, 1
  ret { i64, i64 } %miss
}

define internal void @.ucell.map.mark(ptr %map, i64 %cap, i64 %stride, i64 %position, i32 %delta, i8 %flag) {
entry:
  %ranks = call ptr @.ucell.map.ranks(ptr %map, i64 %cap, i64 %stride)
  %flags = getelementptr i32, ptr %ranks, i64 %cap
  %address = getelementptr i8, ptr %flags, i64 %position
  store i8 %flag, ptr %address, align 1
  %first = add i64 %position, 1
  br label %loop
loop:
  %i = phi i64 [ %first, %entry ], [ %next, %update ]
  %within = icmp ule i64 %i, %cap
  br i1 %within, label %update, label %done
update:
  %index = sub i64 %i, 1
  %p = getelementptr i32, ptr %ranks, i64 %index
  %old = load i32, ptr %p, align 1
  %count = add i32 %old, %delta
  store i32 %count, ptr %p, align 1
  %neg = sub i64 0, %i
  %bit = and i64 %neg, %i
  %next = add i64 %i, %bit
  br label %loop
done:
  ret void
}

define internal i64 @.ucell.map.position(ptr %map, i64 %len, i64 %stride, i64 %ordinal) {
entry:
  %header = call i64 @.ucell.map.header(ptr %map)
  %used = call i64 @.ucell.map.used(i64 %header, i64 %len)
  %dense = icmp eq i64 %len, %used
  br i1 %dense, label %identity, label %init
identity:
  ret i64 %ordinal
init:
  %cap = and i64 %header, 4294967295
  %ranks = call ptr @.ucell.map.ranks(ptr %map, i64 %cap, i64 %stride)
  %count = call i64 @.ucell.map.buckets(i64 %cap)
  br label %loop
loop:
  %bit = phi i64 [ %count, %init ], [ %half, %advance ]
  %prefix = phi i64 [ 0, %init ], [ %new_prefix, %advance ]
  %remaining = phi i64 [ %ordinal, %init ], [ %new_remaining, %advance ]
  %active = icmp ne i64 %bit, 0
  br i1 %active, label %step, label %done
step:
  %test = add i64 %prefix, %bit
  %fits = icmp ule i64 %test, %used
  br i1 %fits, label %rank, label %advance
rank:
  %index = sub i64 %test, 1
  %address = getelementptr i32, ptr %ranks, i64 %index
  %value = load i32, ptr %address, align 1
  %size = zext i32 %value to i64
  %skip = icmp ule i64 %size, %remaining
  %skipped = sub i64 %remaining, %size
  %position = select i1 %skip, i64 %test, i64 %prefix
  %rest = select i1 %skip, i64 %skipped, i64 %remaining
  br label %advance
advance:
  %new_prefix = phi i64 [ %prefix, %step ], [ %position, %rank ]
  %new_remaining = phi i64 [ %remaining, %step ], [ %rest, %rank ]
  %half = lshr i64 %bit, 1
  br label %loop
done:
  ret i64 %prefix
}

define internal ptr @.ucell.map.allocate(i64 %cap, i64 %stride, i1 %indexed) {
entry:
  br i1 %indexed, label %large, label %small
small:
  %buffer = call ptr @.ucell.heap.alloc(i64 0, i64 %cap, i64 %stride, i64 __MAX_MAP_ITEMS__)
  ret ptr %buffer
large:
  %pair = call { i64, i1 } @llvm.umul.with.overflow.i64(i64 %cap, i64 %stride)
  %bytes = extractvalue { i64, i1 } %pair, 0
  %overflow = extractvalue { i64, i1 } %pair, 1
  %nooverflow = xor i1 %overflow, true
  %positive = icmp ugt i64 %cap, 0
  %items_ok = icmp ule i64 %cap, __MAX_MAP_ITEMS__
  %bytes_ok = icmp ule i64 %bytes, __MAX_HEAP_BYTES__
  %a0 = and i1 %positive, %items_ok
  %a = and i1 %a0, %nooverflow
  %valid = and i1 %a, %bytes_ok
  br i1 %valid, label %allocate, label %bad
allocate:
  %buckets = call i64 @.ucell.map.buckets(i64 %cap)
  %bucket_bytes = shl i64 %buckets, 2
  %aux = mul i64 %cap, 5
  %sc_pair = call { i64, i1 } @llvm.uadd.with.overflow.i64(i64 %bucket_bytes, i64 %aux)
  %sidecar = extractvalue { i64, i1 } %sc_pair, 0
  %sc_ov = extractvalue { i64, i1 } %sc_pair, 1
  %pay_pair = call { i64, i1 } @llvm.uadd.with.overflow.i64(i64 %bytes, i64 %sidecar)
  %payload = extractvalue { i64, i1 } %pay_pair, 0
  %pay_ov = extractvalue { i64, i1 } %pay_pair, 1
  %no_sc_ov = xor i1 %sc_ov, true
  %no_pay_ov = xor i1 %pay_ov, true
  %pay_ok = icmp ule i64 %payload, __MAX_HEAP_BYTES__
  %tot_ok0 = and i1 %no_sc_ov, %no_pay_ov
  %tot_ok = and i1 %tot_ok0, %pay_ok
  br i1 %tot_ok, label %do_alloc, label %bad
do_alloc:
  %start = add i64 %bytes, 24
  %total = add i64 %payload, 24
  %memory = call ptr @malloc(i64 %total)
  %allocated = icmp ne ptr %memory, null
  br i1 %allocated, label %initialize, label %bad
initialize:
  store i64 1, ptr %memory, align 8
  %lenp = getelementptr i8, ptr %memory, i64 8
  store i64 0, ptr %lenp, align 8
  %capp = getelementptr i8, ptr %memory, i64 16
  %header = or i64 %cap, 4294967296
  store i64 %header, ptr %capp, align 8
  %slots = getelementptr i8, ptr %memory, i64 %start
  call void @llvm.memset.p0.i64(ptr align 1 %slots, i8 0, i64 %sidecar, i1 false)
  ret ptr %memory
bad:
  call void @llvm.trap()
  unreachable
}

define internal void @.ucell.map.append(ptr %map, i64 %len, i64 %stride, i64 %position, i64 %bucket) {
entry:
  %lenp = getelementptr i8, ptr %map, i64 8
  %live = add i64 %len, 1
  store i64 %live, ptr %lenp, align 8
  %indexed = icmp ne i64 %bucket, -1
  br i1 %indexed, label %add, label %done
add:
  %header = call i64 @.ucell.map.header(ptr %map)
  %cap = and i64 %header, 4294967295
  %plus = add i64 %position, 1
  %encoded = trunc i64 %plus to i32
  %slots = call ptr @.ucell.map.slots(ptr %map, i64 %cap, i64 %stride)
  %slot = getelementptr i32, ptr %slots, i64 %bucket
  store i32 %encoded, ptr %slot, align 1
  call void @.ucell.map.mark(ptr %map, i64 %cap, i64 %stride, i64 %position, i32 1, i8 1)
  %capp = getelementptr i8, ptr %map, i64 16
  %next = add i64 %header, 4294967296
  store i64 %next, ptr %capp, align 8
  br label %done
done:
  ret void
}

define internal void @.ucell.map.erase(ptr %map, i64 %len, i64 %stride, i64 %position, i64 %bucket) {
entry:
  %lenp = getelementptr i8, ptr %map, i64 8
  %live = sub i64 %len, 1
  %indexed = icmp ne i64 %bucket, -1
  br i1 %indexed, label %remove_hash, label %shift
remove_hash:
  %header = call i64 @.ucell.map.header(ptr %map)
  %cap = and i64 %header, 4294967295
  %slots = call ptr @.ucell.map.slots(ptr %map, i64 %cap, i64 %stride)
  %slot = getelementptr i32, ptr %slots, i64 %bucket
  store i32 -1, ptr %slot, align 1
  call void @.ucell.map.mark(ptr %map, i64 %cap, i64 %stride, i64 %position, i32 -1, i8 0)
  br label %done
shift:
  %out = call ptr @.ucell.map.entry(ptr %map, i64 %stride, i64 %position)
  %in = getelementptr i8, ptr %out, i64 %stride
  %rest = sub i64 %live, %position
  %bytes = mul i64 %rest, %stride
  call void @llvm.memmove.p0.p0.i64(ptr align 1 %out, ptr align 1 %in, i64 %bytes, i1 false)
  br label %done
done:
  store i64 %live, ptr %lenp, align 8
  ret void
}

define internal ptr @.ucell.map.copy(ptr %source, i64 %len, i64 %stride, i64 %key_offset, i32 %kind, i64 %need) {
entry:
  %max_bytes = udiv i64 __MAX_HEAP_BYTES__, %stride
  %limited = icmp ult i64 %max_bytes, __MAX_MAP_ITEMS__
  %limit = select i1 %limited, i64 %max_bytes, i64 __MAX_MAP_ITEMS__
  %cap = call i64 @.ucell.heap.vec.storage(i64 %need, i64 %limit)
  %small_limit = load i64, ptr @.ucell.map.small_limit, align 8
  %indexed = icmp ugt i64 %need, %small_limit
  %target = call ptr @.ucell.map.allocate(i64 %cap, i64 %stride, i1 %indexed)
  %header = call i64 @.ucell.map.header(ptr %source)
  %used = call i64 @.ucell.map.used(i64 %header, i64 %len)
  %dense = icmp eq i64 %used, %len
  %small = xor i1 %indexed, true
  %simple = and i1 %dense, %small
  br i1 %simple, label %copy_dense, label %loop
copy_dense:
  %out = getelementptr i8, ptr %target, i64 24
  %in = getelementptr i8, ptr %source, i64 24
  %bytes = mul i64 %len, %stride
  call void @llvm.memcpy.p0.p0.i64(ptr align 1 %out, ptr align 1 %in, i64 %bytes, i1 false)
  %lenp = getelementptr i8, ptr %target, i64 8
  store i64 %len, ptr %lenp, align 8
  ret ptr %target
loop:
  %i = phi i64 [ 0, %entry ], [ %next, %advance ]
  %n = phi i64 [ 0, %entry ], [ %new_n, %advance ]
  %more = icmp ult i64 %i, %used
  br i1 %more, label %active, label %done
active:
  %live = call i1 @.ucell.map.active(ptr %source, i64 %header, i64 %stride, i64 %i)
  br i1 %live, label %copy, label %advance
copy:
  %old = call ptr @.ucell.map.entry(ptr %source, i64 %stride, i64 %i)
  %dest = call ptr @.ucell.map.entry(ptr %target, i64 %stride, i64 %n)
  call void @llvm.memcpy.p0.p0.i64(ptr align 1 %dest, ptr align 1 %old, i64 %stride, i1 false)
  br i1 %indexed, label %hash, label %append
hash:
  %key = call i64 @.ucell.map.read_key(ptr %old, i64 %key_offset, i32 %kind)
  %pair = call { i64, i64 } @.ucell.map.find(ptr %target, i64 %n, i64 %stride, i64 %key_offset, i32 %kind, i64 %key)
  %bucket = extractvalue { i64, i64 } %pair, 1
  br label %append
append:
  %b = phi i64 [ %bucket, %hash ], [ -1, %copy ]
  call void @.ucell.map.append(ptr %target, i64 %n, i64 %stride, i64 %n, i64 %b)
  %written = add i64 %n, 1
  br label %advance
advance:
  %new_n = phi i64 [ %n, %active ], [ %written, %append ]
  %next = add i64 %i, 1
  br label %loop
done:
  ret ptr %target
}
