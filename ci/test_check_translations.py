#!/usr/bin/env python3
"""The stale-translation gate, on hand-built catalogs."""
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location('check_translations', Path(__file__).with_name('check-translations.py'))
gate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gate)


class Stale(unittest.TestCase):
    def test_a_changed_a_new_and_a_removed_message_are_all_stale(self):
        lock = {k: gate.digest(v) for k, v in {'a.same': 'Play', 'a.changed': 'Stop', 'a.gone': 'Old'}.items()}
        now = {k: gate.digest(v) for k, v in {'a.same': 'Play', 'a.changed': 'Pause', 'a.new': 'New'}.items()}
        self.assertEqual(gate.stale(now, lock), ['a.changed', 'a.gone', 'a.new'])

    def test_plural_forms_count_whatever_their_order(self):
        self.assertEqual(gate.digest({'one': '1', 'other': 'n'}), gate.digest({'other': 'n', 'one': '1'}))
        self.assertNotEqual(gate.digest({'one': '1', 'other': 'n'}), gate.digest({'one': '1', 'other': 'm'}))

    def test_accept_names_the_languages_that_did_not_move(self):
        before = {'es': {'a.x': 'Parar'}, 'fr': {'a.x': 'Arrêter'}}
        after = {'es': {'a.x': 'Pausar'}, 'fr': {'a.x': 'Arrêter'}, 'de': {'a.x': 'Pause'}}
        self.assertEqual(gate.untouched(['a.x'], before, after), {'a.x': ['fr']})

    def test_a_new_message_left_in_english_is_named(self):
        english = {'a.x': {'value': 'Next episode'}}
        after = {'be': {'a.x': 'Next episode'}, 'es': {'a.x': 'Siguiente episodio'}}
        self.assertEqual(gate.in_english(['a.x'], english, after), {'a.x': ['be']})


if __name__ == '__main__':
    unittest.main()
