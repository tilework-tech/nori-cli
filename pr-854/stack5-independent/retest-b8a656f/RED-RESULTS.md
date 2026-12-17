# New tests without the fix

From `kit-retest/tests-and-red.sh`. Each check uses the tests at the head, with the named implementation files reverted to the reviewed commit.

```
### RED changed_words_keep_their_emphasis: tests at 2b4a0340e, implementation files tui/src/insert_history.rs tui/src/wrapping.rs from fb26e1e1e
test diff_render::tests::changed_words_keep_their_emphasis_in_terminal_history ... FAILED
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 2046 filtered out; finished in 0.00s
error: test failed, to rerun pass `-p nori-tui --lib`
### RED streaming_cost_stays_linear_when_a_long_paragraph_opens_with_a_marker: tests at b8a656f6a, implementation files tui/src/markdown_stream/settled.rs tui/src/markdown_stream/split.rs from 253082862
test markdown_stream::incremental_tests::streaming_cost_stays_linear_when_a_long_paragraph_opens_with_a_marker ... FAILED
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 2065 filtered out; finished in 269.55s
error: test failed, to rerun pass `-p nori-tui --lib`
### RED a_long_paragraph_with_an_unclosed_marker_still_streams: tests at b8a656f6a, implementation files tui/src/markdown_stream/settled.rs tui/src/markdown_stream/split.rs from 253082862
test markdown_stream::settled_tests::a_long_paragraph_with_an_unclosed_marker_still_streams_before_it_ends ... FAILED
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 2065 filtered out; finished in 0.00s
error: test failed, to rerun pass `-p nori-tui --lib`
TESTSDONE
```
