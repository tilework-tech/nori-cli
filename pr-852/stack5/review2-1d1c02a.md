# #852 after review: description corrected, no product change

Head stays `1d1c02a` on `main`. The PR description now says all three `popup_cover.rs` tests fail on `main` (the two streaming ones because the vt100 test emulator drops rows that scroll out of a region; real tmux keeps them), and that the first proof comment compared `main` with the stack head of that day. Head-pinned captures are in `pr-852/stack5-independent/`.
