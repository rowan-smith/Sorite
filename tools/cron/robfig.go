// Next runs by robfig/cron v3.0.1, the library Kubernetes schedules with.
package main

import (
	"bufio"
	"fmt"
	"os"
	"time"

	"github.com/robfig/cron/v3"
)

func main() {
	zone, _ := time.LoadLocation(os.Args[1])
	start, _ := time.Parse(time.RFC3339, os.Args[2])
	in := bufio.NewScanner(os.Stdin)
	for in.Scan() {
		s, err := cron.ParseStandard(in.Text())
		if err != nil {
			fmt.Printf("%s\tE\n", in.Text())
			continue
		}
		t := start.In(zone)
		out := ""
		for i := 0; i < 8; i++ {
			t = s.Next(t)
			if t.IsZero() {
				break
			}
			out += fmt.Sprintf(" %d", t.Unix())
		}
		fmt.Printf("%s\t%s\n", in.Text(), out)
	}
}
