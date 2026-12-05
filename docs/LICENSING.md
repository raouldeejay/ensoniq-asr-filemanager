# Licensing

This is not legal advice. It records project intent for contributors and for the in-app About sheet.

## Our code

Ensoniq File Manager (`ensiq-core`, `ensiq-cli`, `apps/desktop`) is dual-licensed under **MIT** or **Apache License 2.0** (see `LICENSE-MIT` and `LICENSE-APACHE`). You may use, modify, and distribute it, including commercially.

## What we ship

Original Rust/TypeScript that implements Ensoniq on-disk layouts from published notes, on-disk study, and community tools used as references. Third-party Ensoniq utilities are not bundled in this tree.

## Acknowledgments

Grateful acknowledgment to the people who documented and explored these formats, including Thoralt Franz, Gary Giebler, Steve Quartly, Terje Finstad, Juha Forsten, and others in the Ensoniq community, and to projects such as EnsoniqFS, EpsLin/EpsLinNeo, and Chicken Systems Translator that helped keep the instruments usable.

Ensoniq, ASR, and related names are trademarks of their owners.

## Commercial and open-source product shape

- The **core** (browse, copy, ZuluSCSI, bank path remap, repairs) stays open under MIT/Apache-2.0.
- **Donationware / soft prompts** on distributed binaries are acceptable later if the source tree remains fully buildable without them.
- Possible **paid modules** later (not in this tree yet): bank editor, WAV / sample extraction and conversion. Those would sit beside the free core (open-core), not replace it.

## Dependencies

Cargo and npm dependencies keep their own licenses. Do not add GPL Ensoniq tooling as a linked library dependency.
