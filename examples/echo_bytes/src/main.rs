use std::slice;

const TAG_BYTEARRAY: u32 = 0x4241_5252; // "BARR"

unsafe extern "C" {
    fn __mimoid_alloc(size: i64) -> *mut u8;
    fn __mimoid_drop(val: u64);
    fn __mimoid_heap_in_use() -> i64;
    fn echoBytes(b: u64) -> u64;
}

fn alloc_bytearray(bytes: &[u8]) -> u64 {
    let aligned = (bytes.len() + 7) & !7;
    let total = 16 + aligned;
    // SAFETY: `__mimoid_alloc` returns an 8-byte aligned zero-initialized buffer of `total` bytes.
    let ptr = unsafe { __mimoid_alloc(total as i64) };
    assert!(!ptr.is_null(), "__mimoid_alloc returned null");
    // SAFETY: `ptr` is valid for at least 16 + `bytes.len()` bytes.
    unsafe {
        let hdr = ptr.cast::<u32>();
        hdr.add(0).write(1); // rc = 1 (ownership transferred to callee)
        hdr.add(1).write(TAG_BYTEARRAY);
        hdr.add(2).write(bytes.len() as u32);
        hdr.add(3).write(0); // ptr_mask = 0
        if !bytes.is_empty() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.add(16), bytes.len());
        }
    }
    ptr as usize as u64
}

fn read_tuple_and_drop(tup: u64) -> (i64, Vec<u8>) {
    assert!(tup != 0 && (tup & 7) == 0, "invalid tuple pointer {tup:#x}");
    // SAFETY: `tup` is a valid `_Tuple2` object returned by `echoBytes`.
    unsafe {
        let th = tup as usize as *const u32;
        let tag = th.add(1).read();
        assert!(tag == 1 || tag == 105, "expected _Tuple2 tag 1 or 105, got {tag}");
        assert_eq!(th.add(2).read(), 2, "expected _Tuple2 arity 2");
        let fields = tup as usize as *const u64;
        let raw_len = fields.add(2).read();
        let len = if (raw_len & 1) == 1 {
            (raw_len as i64) >> 1
        } else {
            raw_len as i64
        };
        let bp = fields.add(3).read();
        assert!(bp != 0 && (bp & 7) == 0, "unaligned ByteString {bp:#x}");
        let bh = bp as usize as *const u32;
        assert_eq!(bh.add(1).read(), TAG_BYTEARRAY, "expected BARR tag");
        let blen = bh.add(2).read() as usize;
        assert_eq!(bh.add(3).read(), 0, "expected ByteString ptr_mask == 0");
        assert_eq!(blen as i64, len, "tuple length mismatch");
        let payload = (bp as usize as *const u8).add(16);
        let out = slice::from_raw_parts(payload, blen).to_vec();
        __mimoid_drop(tup);
        (len, out)
    }
}

fn call_echo_bytes(input: &[u8]) -> (i64, Vec<u8>) {
    let arg = alloc_bytearray(input);
    // SAFETY: `arg` has rc = 1 and valid `TAG_BYTEARRAY` layout.
    let tup = unsafe { echoBytes(arg) };
    read_tuple_and_drop(tup)
}

fn main() {
    let big: Vec<u8> = (0..1_048_576usize)
        .map(|i| ((i.wrapping_mul(131)).wrapping_add(i >> 8)) as u8)
        .collect();
    let cases: [&[u8]; 5] = [b"", b"\x00", b"\xff", b"\xc3\x28", &big];
    for input in cases {
        let (len, out) = call_echo_bytes(input);
        assert_eq!(len as usize, input.len());
        assert_eq!(out, input);
    }

    let mut after_first = 0;
    for i in 0..10_000 {
        let (len, out) = call_echo_bytes(b"\x00\xc3\x28\xff");
        assert_eq!(len, 4);
        assert_eq!(out, b"\x00\xc3\x28\xff");
        if i == 0 {
            // SAFETY: `__mimoid_heap_in_use` takes no arguments and reads runtime state.
            after_first = unsafe { __mimoid_heap_in_use() };
        }
    }
    // SAFETY: `__mimoid_heap_in_use` takes no arguments and reads runtime state.
    let after_all = unsafe { __mimoid_heap_in_use() };
    assert!(
        after_all - after_first < 4096,
        "heap grew too much: first={after_first}, last={after_all}"
    );
    println!("echo_bytes example passed (first={after_first}, last={after_all})");
}
