#!/bin/sh
# The selection originates in the source fixture, independently of either runner.
printf 'test\texpect_fixture.ml:1:1\n'
printf 'expect\texpect_fixture.ml:1:1\t2:3\t\n'
printf 'expect\texpect_fixture.ml:1:1\t4:3\t6669727374\n'
printf 'test\texpect_fixture.ml:7:1\n'
printf 'expect\texpect_fixture.ml:7:1\t9:3\t7365636f6e64\n'
printf 'test\texpect_fixture.ml:12:1\n'
printf 'expect\texpect_fixture.ml:12:1\t14:3\t6578706563746564\n'
