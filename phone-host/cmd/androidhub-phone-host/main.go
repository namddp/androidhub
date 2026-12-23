package main

import (
	"bufio"
	"encoding/json"
	"flag"
	"fmt"
	"os"
	"os/exec"
	"strings"
)

type ControlCmd struct {
	Action string `json:"action"`
	X      int    `json:"x,omitempty"`
	Y      int    `json:"y,omitempty"`
	Text   string `json:"text,omitempty"`
}

func main() {
	workspace := flag.String("workspace", "", "Android workspace path")
	phoneID := flag.String("phone", "", "Phone UUID")
	port := flag.Int("port", 6200, "ADB port")
	runtime := flag.String("runtime", "adb", "Runtime mode: adb | vm")
	adbPath := flag.String("adb", "adb", "Path to adb executable")
	stdinCtrl := flag.Bool("stdin-control", false, "Read JSON commands from stdin")
	flag.Parse()

	fmt.Printf("androidhub-phone-host started: phone=%s runtime=%s port=%d workspace=%s\n",
		*phoneID, *runtime, *port, *workspace)

	if !*stdinCtrl {
		return
	}

	scanner := bufio.NewScanner(os.Stdin)
	target := fmt.Sprintf("127.0.0.1:%d", *port)
	for scanner.Scan() {
		line := strings.TrimSpace(scanner.Text())
		if line == "" {
			continue
		}
		var cmd ControlCmd
		if err := json.Unmarshal([]byte(line), &cmd); err != nil {
			fmt.Fprintf(os.Stderr, "invalid command: %v\n", err)
			continue
		}
		switch cmd.Action {
		case "tap":
			_ = exec.Command(*adbPath, "-s", target, "shell", "input", "tap", fmt.Sprint(cmd.X), fmt.Sprint(cmd.Y)).Run()
		case "text":
			_ = exec.Command(*adbPath, "-s", target, "shell", "input", "text", cmd.Text).Run()
		case "stop":
			return
		}
	}
}
