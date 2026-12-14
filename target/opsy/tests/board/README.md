# OpSy board tests

Use the Python interpreter CMake selected for the tests. From the repository
root, install the DWARF reader used to locate the ring anchor:

```sh
python -m pip install -r target/opsy/tests/board/requirements.txt
```

Configure `target/opsy/tests` as in its `CMakeLists.txt` with `OPSY_TARGET=m33`
and `-DKYMO_OPSY_BOARD=<ST-Link serial>` for a NUCLEO-H563ZI. Build the images
with debug information intact, then run `ctest --test-dir <build> -R opsy_board`.
The tests flash the board through probe-rs.

To check that `retune()` touches no register before `start()`, the board test
counts calls to the shared accessor and the `register-access` test in
`target/tests` checks the source for direct accesses that would bypass it.
