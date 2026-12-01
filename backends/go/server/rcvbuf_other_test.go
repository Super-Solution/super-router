// SPDX-License-Identifier: Apache-2.0

//go:build !unix

package server_test

import "net"

// smallReceiveBuffer has no portable socket option here; the flood is large enough to fill default buffers too.
func smallReceiveBuffer() net.Dialer { return net.Dialer{} }
