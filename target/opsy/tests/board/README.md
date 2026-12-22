# OpSy board tests

Use the Python interpreter CMake selected for the tests. From the repository
root, install the DWARF reader used to locate the ring anchor:

```sh
python -m pip install -r target/opsy/tests/board/requirements.txt
```

Configure `target/opsy/tests` as in its `CMakeLists.txt` with `OPSY_TARGET=m33`
and `-DKYMO_OPSY_BOARD=<VID:PID:SERIAL>` for a NUCLEO-H563ZI. Build the images
with debug information intact, then run `ctest --test-dir <build> -R opsy_board`.
The tests flash the board through probe-rs; their scripts are
`target/tests/opsy_board*.py`.

A probe is named the same way for every board, in `--probe-id` and in the CMake
options (`KYMO_OPSY_BOARD`, `KYMO_FREERTOS_BOARD`, `KYMO_BOARD_H743`):
`VID:PID:SERIAL`, as `probe-rs list` prints it, `0483:374e:<serial number>` for
an ST-Link V3. A serial number alone is refused: `kymo record` does not take it.

To check that a second `start()` touches no register, the board test
counts calls to the shared accessor and the `register-access` test in
`target/tests` checks the source for direct accesses that would bypass it.
