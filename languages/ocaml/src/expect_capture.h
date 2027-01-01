#ifndef MIMOID_OCAML_EXPECT_CAPTURE_H
#define MIMOID_OCAML_EXPECT_CAPTURE_H

#include <stdint.h>

/* The approved runner supplies a writable regular file in its trial directory.
   These process-wide operations are for one sequential capture at a time.
   Failures return -1 and set errno. After an unsuccessful restoration,
   subsequent captures are refused. */
int mimoid_ocaml_expect_begin(int output_fd);
int mimoid_ocaml_expect_finish(void);
int64_t mimoid_ocaml_expect_position(void);
int mimoid_ocaml_expect_flush(void);

#endif
