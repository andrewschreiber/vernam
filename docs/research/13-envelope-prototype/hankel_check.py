"""Check: for T[i][j] = s[i+j] (m x n, seed n+m-1 bits), the map s -> u = T^T r is onto F2^n
for every r != 0, so u is uniform when s is uniform. Exhaustive over r for small (m, n), via
GF(2) rank of the linear map s -> u."""
import itertools, sys


def rank_gf2(rows):
    rows = list(rows)
    r = 0
    ncols = max((x.bit_length() for x in rows), default=0)
    for col in range(ncols):
        piv = None
        for i in range(r, len(rows)):
            if rows[i] >> col & 1:
                piv = i
                break
        if piv is None:
            continue
        rows[r], rows[piv] = rows[piv], rows[r]
        for i in range(len(rows)):
            if i != r and rows[i] >> col & 1:
                rows[i] ^= rows[r]
        r += 1
    return r


def check(m, n):
    L = n + m - 1
    for rv in range(1, 1 << m):
        # u_j = sum_i r_i s[i+j]; row j of the map is a bitmask over seed indices.
        rows = []
        for j in range(n):
            mask = 0
            for i in range(m):
                if rv >> i & 1:
                    mask ^= 1 << (i + j)
            rows.append(mask)
        if rank_gf2(rows) != n:
            return False, rv
    return True, None


if __name__ == "__main__":
    ok_all = True
    for m in range(1, 9):
        for n in range(1, 17):
            ok, bad = check(m, n)
            ok_all &= ok
            if not ok:
                print("FAIL", m, n, bad)
    print("all (m<=8, n<=16) full rank:", ok_all)
