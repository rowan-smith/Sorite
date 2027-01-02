package shop;

import javax.annotation.processing.Generated;

@Generated(
    value = "org.mapstruct.ap.MappingProcessor",
    date = "2027-01-02T08:38:16+0000",
    comments = "version: 1.6.3, compiler: javac, environment: Java 21.0.13.1 (Ubuntu)"
)
public class ItemMapperImpl implements ItemMapper {

    @Override
    public Item copy(Item a) {
        if ( a == null ) {
            return null;
        }

        Item item = new Item();

        item.setName( a.getName() );

        return item;
    }
}
