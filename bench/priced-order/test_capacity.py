import unittest

from capacity import dispatch
from score_capacity import metrics, replay


class ArrivalTests(unittest.TestCase):
    def test_queue_and_shared_ack(self):
        now = 0

        def sleep(seconds):
            nonlocal now
            now += round(seconds * 1e9)

        def execute(value):
            sleep(.003)
            return value

        def batch(chunk):
            sleep(.001)
            return [item for item, _ in chunk]

        calls = dispatch([(n, n) for n in range(5)], execute, batch, 1000, 2,
                         lambda: now, sleep)
        self.assertEqual(calls, [[0,3000000,1],[3000000,4000000,2],[4000000,5000000,2]])
        self.assertEqual(metrics([(0,3_000_000,3_000_000,3_000_000),
                                  (2_000_000,1_000_000,3_000_000,4_000_000)],3_000_000),
                         [2.,3.,3.,0.,1,1.])

    def test_overload_replay(self):
        calls = [[0,600000000,1],[600000000,1100000000,2],[1100000000,1200000000,1]]
        orders, peak = replay(calls, 4, 2, 1)
        self.assertEqual(peak, 2)
        self.assertEqual(metrics(orders, 10**9), [350.,600.,850.,100.,1,200.])
        for bad in (calls[:-1], calls*2, [[0,1,2]], [[0,1,1],[1,2,1]],
                    [calls[0],[600000000,610000000,1],*calls[1:]],
                    [calls[0],[550000000,1100000000,2],calls[2]]):
            with self.assertRaises(ValueError):
                replay(bad, 4, 2, 1)

    def test_wrong_result(self):
        with self.assertRaises(ValueError):
            dispatch([(0, 1)], lambda x:x, None, 1, 1)


if __name__ == "__main__":
    unittest.main()
