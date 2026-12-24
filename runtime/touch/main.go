package main

import (
	"encoding/binary"
	"encoding/json"
	"fmt"
	"io"
	"os"
	"time"
)

type TouchFrame struct {
	DelayUs int64      `json:"delay_us"`
	Events  [][3]int32 `json:"events"`
}

type TouchScript struct {
	Device string       `json:"device"`
	Frames []TouchFrame `json:"frames"`
}

// Linux 64-bit struct input_event (24 bytes):
//   int64  tv_sec
//   int64  tv_usec
//   uint16 type
//   uint16 code
//   int32  value
func packFrame(events [][3]int32, now time.Time) []byte {
	buf := make([]byte, len(events)*24)
	sec := uint64(now.Unix())
	usec := uint64(now.Nanosecond() / 1000)
	for i, ev := range events {
		off := i * 24
		binary.LittleEndian.PutUint64(buf[off:off+8], sec)
		binary.LittleEndian.PutUint64(buf[off+8:off+16], usec)
		binary.LittleEndian.PutUint16(buf[off+16:off+18], uint16(ev[0]))
		binary.LittleEndian.PutUint16(buf[off+18:off+20], uint16(ev[1]))
		binary.LittleEndian.PutUint32(buf[off+20:off+24], uint32(ev[2]))
	}
	return buf
}

func main() {
	var raw []byte
	var err error
	if len(os.Args) > 1 && os.Args[1] != "-" {
		raw, err = os.ReadFile(os.Args[1])
	} else {
		raw, err = io.ReadAll(os.Stdin)
	}
	if err != nil {
		fmt.Fprintf(os.Stderr, "read input: %v\n", err)
		os.Exit(1)
	}

	var script TouchScript
	if err := json.Unmarshal(raw, &script); err != nil {
		fmt.Fprintf(os.Stderr, "decode json: %v\n", err)
		os.Exit(1)
	}
	if script.Device == "" {
		fmt.Fprintln(os.Stderr, "missing device path")
		os.Exit(1)
	}

	f, err := os.OpenFile(script.Device, os.O_WRONLY, 0)
	if err != nil {
		fmt.Fprintf(os.Stderr, "open %s: %v\n", script.Device, err)
		os.Exit(2)
	}
	defer f.Close()

	for _, frame := range script.Frames {
		if frame.DelayUs > 0 {
			time.Sleep(time.Duration(frame.DelayUs) * time.Microsecond)
		}
		if len(frame.Events) == 0 {
			continue
		}
		buf := packFrame(frame.Events, time.Now())
		if _, err := f.Write(buf); err != nil {
			fmt.Fprintf(os.Stderr, "write %s: %v\n", script.Device, err)
			os.Exit(3)
		}
	}
}
