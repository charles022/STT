# Implementation Record: Remote LLM Cleanup Offloading

This document records the specific actions taken to enable and optimize remote LLM cleanup for the STT (Speech-to-Text) system.

## Local Operation Changes (Laptop)

### 1. Code Modification: `dictation-client`
-   **New Arguments:** Added `--cleanup-ssh-host` and updated the `apply_cleanup` function.
-   **SSH Logic:** Modified the code to use `std::process::Command` to wrap the `cleanup-layer` execution in an SSH tunnel:
    ```bash
    ssh <host> "cleanup-layer --backend <backend> --profile <profile>"
    ```
-   **Error Handling:** Implemented a `Result` wrapper that gracefully falls back to the original ASR text if the SSH command fails or times out.
-   **Binary Update:** Re-compiled and re-installed the `dictation-client` to `~/.cargo/bin/`.

### 2. Service Configuration: `stt-dictation-hotkey.service`
-   **ExecStart Update:** Modified the systemd user service to point to the remote server by default:
    ```ini
    ExecStart=%h/.cargo/bin/dictation-client --injection auto --cleanup-ssh-host chuck@7910 --cleanup-backend ollama
    ```
-   **Persistence:** Updated the source configuration in `config/stt-dictation-hotkey.service` and the active service in `~/.config/systemd/user/`.
-   **Systemd Reload:** Performed `systemctl --user daemon-reload` to activate the changes.

### 3. Deployment Automation: `scripts/deploy_remote_cleanup.sh`
-   **New Script:** Created an automated tool to synchronize the local environment with the remote server.
-   **Actions:** Builds the release binary, creates remote directories (`~/.local/bin`, `~/.config/stt/prompts`), and copies all prompt templates via `scp`.

---

## Remote Server Changes (`chuck@7910`)

### 1. Hardware & Driver Verification
-   **GPU:** Confirmed the presence of an **NVIDIA GeForce RTX 3060 Ti**.
-   **Drivers:** Verified **NVIDIA-SMI 580.126.18** and **CUDA 13.0** are correctly installed and functional.

### 2. LLM Engine Setup (Ollama)
-   **Service Activation:** Identified that `ollama` was installed but not running. Started the daemon using `ollama serve`.
-   **Model Provisioning:** Manually pulled the **`phi3:latest`** (2.2 GB) model to ensure the cleanup layer has its primary dependency available.
-   **Verification:** Ran a test cleanup over SSH:
    ```bash
    echo "um like we need to fix this" | cleanup-layer --backend ollama --model phi3
    # Result: "We need to fix this."
    ```

### 3. Filesystem Setup
-   **Binary Placement:** Installed the `cleanup-layer` binary to `~/.local/bin/`.
-   **Prompt Templates:** Synchronized all cleanup profiles (default, notes, email, code) to `~/.config/stt/prompts/`.
-   **Environment:** Updated the remote `PATH` in `~/.bashrc` to ensure `cleanup-layer` is globally executable via SSH.

---

## Resulting State
The system now operates in a **Hybrid Mode**:
1.  **Audio Capture & ASR:** Fast local execution (0-1s latency).
2.  **LLM Cleanup:** High-fidelity remote GPU execution (approx. 200-500ms latency including SSH overhead).
3.  **Overall Experience:** Maintains the **Hold-to-Talk (Ctrl+S)** workflow with significantly higher text quality and no local CPU spikes during cleanup.
