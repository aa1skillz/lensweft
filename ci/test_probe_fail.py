import unittest

class Probe(unittest.TestCase):
    def test_deliberate_failure(self):
        self.fail("deliberate probe failure")
