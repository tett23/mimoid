use super::*;

enum EntrySink {
    WasiP1 {
        fd_write: u32,
        proc_exit: u32,
        uncaught: Option<UncaughtReport>,
    },
    Component {
        get_stdout: u32,
        write_flush: u32,
        drop_stream: u32,
    },
}

/// The function that the entry calls.
#[derive(Clone, Copy)]
pub(super) struct EntryTarget {
    pub(super) func: u32,
    /// Its value is the exit code, and is not printed (ADR 0196).
    pub(super) is_exit_code: bool,
}

/// How a WASI P1 executable reports an uncaught exception (ADR 0167).
pub(super) struct UncaughtReport {
    /// Global that holds the last runtime error, when the module has one.
    pub(super) gl_error: Option<u32>,
    /// Address of the `(ptr, len)` iovec of `UNCAUGHT_EXCEPTION_MESSAGE`.
    pub(super) iov: i32,
}

pub(super) fn build_wasip1_start(
    entry: Option<EntryTarget>,
    exc_active_gl: Option<u32>,
    uncaught: Option<UncaughtReport>,
) -> Vec<u8> {
    build_entry_func(
        entry,
        exc_active_gl,
        EntrySink::WasiP1 {
            fd_write: 0,
            proc_exit: 1,
            uncaught,
        },
    )
}

pub(super) fn build_wasip2_run(entry: Option<EntryTarget>, exc_active_gl: Option<u32>) -> Vec<u8> {
    build_entry_func(
        entry,
        exc_active_gl,
        EntrySink::Component {
            get_stdout: 0,
            write_flush: 1,
            drop_stream: 2,
        },
    )
}

fn build_entry_func(
    entry: Option<EntryTarget>,
    exc_active_gl: Option<u32>,
    sink: EntrySink,
) -> Vec<u8> {
    // locals: 0=val(i64), 1=u(i64), 2=ptr(i32), 3=len(i32), 4=is_neg(i32), 5=pos(i32), 6=stream(i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I64);
    write_u32_leb(&mut b, 5);
    b.push(VALTYPE_I32);

    if let Some(target) = entry {
        if let EntrySink::Component { get_stdout, .. } = sink {
            b.push(0x10);
            write_u32_leb(&mut b, get_stdout);
            b.push(0x21);
            write_u32_leb(&mut b, 6);
        }

        b.push(0x10);
        write_u32_leb(&mut b, target.func);
        b.push(0x21);
        write_u32_leb(&mut b, 0);

        if let Some(ea) = exc_active_gl {
            b.push(0x23);
            write_u32_leb(&mut b, ea);
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            if let EntrySink::WasiP1 {
                fd_write,
                proc_exit,
                uncaught: Some(report),
            } = &sink
            {
                if let Some(gl_error) = report.gl_error {
                    b.push(0x41);
                    write_i32_leb(&mut b, ERR_UNCAUGHT_EXCEPTION);
                    b.push(0x24);
                    write_u32_leb(&mut b, gl_error);
                }
                b.push(0x41);
                write_i32_leb(&mut b, 2);
                b.push(0x41);
                write_i32_leb(&mut b, report.iov);
                push_runtime_error_exit(&mut b, 16, *fd_write, *proc_exit);
            }
            b.push(0x00); // unreachable: components trap; `proc_exit` does not return
            b.push(0x0B);
        }

        if target.is_exit_code {
            b.push(0x20);
            write_u32_leb(&mut b, 0);
            match sink {
                EntrySink::WasiP1 { proc_exit, .. } => {
                    b.push(0xA7);
                    b.push(0x10);
                    write_u32_leb(&mut b, proc_exit);
                }
                EntrySink::Component { drop_stream, .. } => {
                    b.push(0x20);
                    write_u32_leb(&mut b, 6);
                    b.push(0x10);
                    write_u32_leb(&mut b, drop_stream);
                    b.push(0x42);
                    write_i64_leb(&mut b, 0);
                    b.push(0x52); // i64.ne: `run` fails unless the value is 0
                }
            }
            b.push(0x0B);
            return b;
        }

        // Check whether val is an aligned heap TAG_STRING pointer.
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x42);
        write_i64_leb(&mut b, DATA_BASE as i64);
        b.push(0x59); // i64.ge_s
        b.push(0x04);
        b.push(VALTYPE_I32);
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x42);
        write_i64_leb(&mut b, i32::MAX as i64);
        b.push(0x57); // i64.le_s
        b.push(0x04);
        b.push(VALTYPE_I32);
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0xA7);
        b.push(0x22);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 12);
        b.push(0x6A);
        b.push(0x23);
        write_u32_leb(&mut b, 0); // global.get $heap_ptr
        b.push(0x4D); // i32.le_u
        b.push(0x04);
        b.push(VALTYPE_I32);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 7);
        b.push(0x71);
        b.push(0x45);
        b.push(0x04);
        b.push(VALTYPE_I32);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 4);
        b.push(0x41);
        write_i32_leb(&mut b, TAG_STRING);
        b.push(0x46); // i32.eq
        b.push(0x05);
        b.push(0x41);
        write_i32_leb(&mut b, 0);
        b.push(0x0B);
        b.push(0x05);
        b.push(0x41);
        write_i32_leb(&mut b, 0);
        b.push(0x0B);
        b.push(0x05);
        b.push(0x41);
        write_i32_leb(&mut b, 0);
        b.push(0x0B);
        b.push(0x05);
        b.push(0x41);
        write_i32_leb(&mut b, 0);
        b.push(0x0B);

        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        // String branch: ptr = local[2] + 16, len = [local[2] + 8], mem[63] = '\n'
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0xA7);
        b.push(0x22);
        write_u32_leb(&mut b, 2);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 8);
        b.push(0x21);
        write_u32_leb(&mut b, 3);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 16);
        b.push(0x6A);
        b.push(0x21);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 63);
        b.push(0x41);
        write_i32_leb(&mut b, 10);
        b.push(0x3A);
        write_u32_leb(&mut b, 0);
        write_u32_leb(&mut b, 0);
        match sink {
            EntrySink::WasiP1 { fd_write, .. } => {
                emit_store_i32(&mut b, 0, 2);
                emit_store_i32(&mut b, 4, 3);
                b.push(0x41);
                write_i32_leb(&mut b, 8);
                b.push(0x41);
                write_i32_leb(&mut b, 63);
                b.push(0x36);
                write_u32_leb(&mut b, 2);
                write_u32_leb(&mut b, 0);
                b.push(0x41);
                write_i32_leb(&mut b, 12);
                b.push(0x41);
                write_i32_leb(&mut b, 1);
                b.push(0x36);
                write_u32_leb(&mut b, 2);
                write_u32_leb(&mut b, 0);
                emit_fd_write_call(&mut b, fd_write, 2);
            }
            EntrySink::Component { write_flush, .. } => {
                b.push(0x20);
                write_u32_leb(&mut b, 3);
                b.push(0x41);
                write_i32_leb(&mut b, 0);
                b.push(0x4A); // i32.gt_s
                b.push(0x04);
                b.push(BLOCKTYPE_EMPTY);
                emit_p2_write_flush(&mut b, write_flush, 6, 2, 3);
                b.push(0x0B);
                b.push(0x20);
                write_u32_leb(&mut b, 6);
                b.push(0x41);
                write_i32_leb(&mut b, 63);
                b.push(0x41);
                write_i32_leb(&mut b, 1);
                b.push(0x41);
                write_i32_leb(&mut b, 0);
                b.push(0x10);
                write_u32_leb(&mut b, write_flush);
            }
        }
        b.push(0x05);
        // Integer decimal branch: mem[127] = '\n', write digits backwards from 127
        b.push(0x41);
        write_i32_leb(&mut b, 127);
        b.push(0x41);
        write_i32_leb(&mut b, 10);
        b.push(0x3A);
        write_u32_leb(&mut b, 0);
        write_u32_leb(&mut b, 0);
        b.push(0x41);
        write_i32_leb(&mut b, 127);
        b.push(0x21);
        write_u32_leb(&mut b, 5);

        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x53); // i64.lt_s
        b.push(0x22);
        write_u32_leb(&mut b, 4);
        b.push(0x04);
        b.push(VALTYPE_I64);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x7D); // i64.sub
        b.push(0x05);
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x0B);
        b.push(0x21);
        write_u32_leb(&mut b, 1);

        b.push(0x03);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 5);
        b.push(0x41);
        write_i32_leb(&mut b, 1);
        b.push(0x6B);
        b.push(0x22);
        write_u32_leb(&mut b, 5);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x42);
        write_i64_leb(&mut b, 10);
        b.push(0x82); // i64.rem_u
        b.push(0xA7);
        b.push(0x41);
        write_i32_leb(&mut b, 48);
        b.push(0x6A);
        b.push(0x3A);
        write_u32_leb(&mut b, 0);
        write_u32_leb(&mut b, 0);

        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x42);
        write_i64_leb(&mut b, 10);
        b.push(0x80); // i64.div_u
        b.push(0x22);
        write_u32_leb(&mut b, 1);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x52); // i64.ne
        b.push(0x0D);
        write_u32_leb(&mut b, 0);
        b.push(0x0B);

        b.push(0x20);
        write_u32_leb(&mut b, 4);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 5);
        b.push(0x41);
        write_i32_leb(&mut b, 1);
        b.push(0x6B);
        b.push(0x22);
        write_u32_leb(&mut b, 5);
        b.push(0x41);
        write_i32_leb(&mut b, 45); // '-'
        b.push(0x3A);
        write_u32_leb(&mut b, 0);
        write_u32_leb(&mut b, 0);
        b.push(0x0B);

        // ptr = pos, len = 128 - pos
        b.push(0x20);
        write_u32_leb(&mut b, 5);
        b.push(0x21);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 128);
        b.push(0x20);
        write_u32_leb(&mut b, 5);
        b.push(0x6B);
        b.push(0x21);
        write_u32_leb(&mut b, 3);

        match sink {
            EntrySink::WasiP1 { fd_write, .. } => {
                emit_store_i32(&mut b, 0, 2);
                emit_store_i32(&mut b, 4, 3);
                emit_fd_write_call(&mut b, fd_write, 1);
            }
            EntrySink::Component { write_flush, .. } => {
                emit_p2_write_flush(&mut b, write_flush, 6, 2, 3);
            }
        }
        b.push(0x0B);

        if let EntrySink::Component { drop_stream, .. } = sink {
            b.push(0x20);
            write_u32_leb(&mut b, 6);
            b.push(0x10);
            write_u32_leb(&mut b, drop_stream);
        }
    }

    match sink {
        EntrySink::WasiP1 { proc_exit, .. } => {
            b.push(0x41);
            write_i32_leb(&mut b, 0);
            b.push(0x10);
            write_u32_leb(&mut b, proc_exit);
        }
        EntrySink::Component { .. } => {
            b.push(0x41);
            write_i32_leb(&mut b, 0);
        }
    }
    b.push(0x0B);
    b
}

fn emit_store_i32(b: &mut Vec<u8>, addr: i32, local_idx: u32) {
    b.push(0x41);
    write_i32_leb(b, addr);
    b.push(0x20);
    write_u32_leb(b, local_idx);
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, 0);
}

fn emit_fd_write_call(b: &mut Vec<u8>, fd_write: u32, iov_count: i32) {
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x41);
    write_i32_leb(b, iov_count);
    b.push(0x41);
    write_i32_leb(b, 16);
    b.push(0x10);
    write_u32_leb(b, fd_write);
    b.push(0x1A); // drop
}

fn emit_p2_write_flush(
    b: &mut Vec<u8>,
    write_flush: u32,
    stream_local: u32,
    ptr_local: u32,
    len_local: u32,
) {
    b.push(0x20);
    write_u32_leb(b, stream_local);
    b.push(0x20);
    write_u32_leb(b, ptr_local);
    b.push(0x20);
    write_u32_leb(b, len_local);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x10);
    write_u32_leb(b, write_flush);
}
