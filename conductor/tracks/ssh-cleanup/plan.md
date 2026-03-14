# Implementation Plan: Remote LLM Cleanup via SSH

Offload the compute-intensive LLM cleanup process to a remote SSH server to improve local performance on laptops.

## Objective
Update the `dictation-client` to support an optional `--cleanup-ssh-host` parameter. When provided, the client will execute the `cleanup-layer` on a remote server via SSH, piping the transcription text to it and receiving the cleaned text back.

## Key Files & Context
- `dictation-client/src/main.rs`: The primary orchestrator of the dictation pipeline.
- `cleanup-layer/src/main.rs`: The tool that performs the actual cleanup (it will need to be installed on the remote server).

## Implementation Steps

### 1. Update `dictation-client` CLI Arguments
- [x] Add `cleanup_ssh_host: Option<String>` to the `Args` struct.
- [x] Support host-based remote cleanup via SSH.

### 2. Modify `apply_cleanup` in `dictation-client`
- [x] Implement SSH execution logic for `cleanup-layer`.
- [x] Add error handling and fallback to raw ASR text.
- [x] Pass `cleanup_ssh_host` from `main`.

### 3. Deployment Helper
- [x] Create `scripts/deploy_remote_cleanup.sh` to automate remote setup.


## Verification & Testing
- **Local Simulation:** Test by pointing `--cleanup-ssh-host` to `localhost` (assuming local SSH is configured).
- **Mock SSH Test:** Verify that the command string is correctly constructed and handles input/output as expected.
- **Latency Check:** Measure the total pipeline time with local vs. remote cleanup to ensure it actually improves performance.
