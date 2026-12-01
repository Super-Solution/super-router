// SPDX-License-Identifier: Apache-2.0

//go:build unix

package server_test

import (
	"net"
	"syscall"
)

// smallReceiveBuffer dials with a tiny receive buffer, so a client that never reads fills the socket quickly.
func smallReceiveBuffer() net.Dialer {
	return net.Dialer{Control: func(_, _ string, c syscall.RawConn) error {
		return c.Control(func(fd uintptr) { _ = syscall.SetsockoptInt(int(fd), syscall.SOL_SOCKET, syscall.SO_RCVBUF, 4096) })
	}}
}
